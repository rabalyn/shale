//! A merge of the sync that was cut off (#1381, SYNC-124; in the core git service because the history snapshot puts right what a call left too): the window was closed or the program died between git's merge
//! and the commit that settles it, so the notes show `<<<<<<<` and every later sync refused ("git is in the middle of a merge").
//!
//! Before the sync merges it writes a note into the git folder (`shale-merge.json`: the two commits and the copies of ignored files it made);
//! it removes it when the merge is committed or undone. The next sync that finds the note undoes what is left:
//!
//! - **the merge is still going** (`MERGE_HEAD` is the note's commit): every file that differs from the local commit and is none of the texts git
//!   knows is written as a conflict copy **first** (a text with conflict markers goes to `<git folder>/shale-recovered/<stamp>/<path>` and is
//!   reported with its path), every source is read again, and only then the tree is reset to the local commit (`git reset --hard`, which, unlike
//!   `merge --abort`, does not fail on a file that merged cleanly and was edited since); an ignored file the merge replaced is put back from its copy;
//! - **the program died while git wrote the files, before it was a merge** (no `MERGE_HEAD`, `HEAD` is the note's commit): nothing is reset (the
//!   person may have aborted and gone on working); a file with markers that `HEAD`'s version does not have is kept in the git folder, reported, and restored from `HEAD`.
//!
//! A merge without our note (one the person started in git) is left alone (SYNC-005).

use crate::git::incoming::{self, Saved};
use crate::git::partial::{At, Before, Call};
use crate::git::{self, names, rev, same_name, Git, Options, TreeGuard, TreeLock};
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(AsRef::<OsStr>::as_ref(&$a)),*] };
}

#[derive(Serialize, Deserialize)]
struct Note {
    ours: String,
    theirs: String,
    /// (file, copy) of the ignored files the sync copied aside before the merge (SYNC-121).
    #[serde(default)]
    kept: Vec<(PathBuf, PathBuf)>,
    /// The same for a pair of which a name is not valid UTF-8 (the bytes, #1475): JSON text cannot hold such a name, so the pairs of names that are text keep their form of
    /// before (an older Shale reads them as it did), and only these go here. A note of an older Shale has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    kept_raw: Vec<(Vec<u8>, Vec<u8>)>,
    /// The names of the one file that stood for two names this disk takes as one, which the sync removed before its merge (SYNC-143), as bytes. A cut-off merge puts the file back
    /// (`same_name::write_missing`) once the tree is as it was. A note of an older Shale has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    released: Vec<Vec<u8>>,
    /// What was seen before git wrote the files (SYNC-200). A note of an older Shale has none.
    #[serde(default)]
    before: Before,
}

impl Note {
    /// The pairs of both lists, as paths.
    fn kept_pairs(&self) -> Result<Vec<(PathBuf, PathBuf)>, String> {
        let mut all = self.kept.clone();
        for (file, copy) in &self.kept_raw {
            all.push((names::path_of(file)?, names::path_of(copy)?));
        }
        Ok(all)
    }

    /// The names of the files removed before the merge, as paths.
    fn released_paths(&self) -> Result<Vec<PathBuf>, String> {
        self.released.iter().map(|bytes| names::path_of(bytes)).collect()
    }
}

fn note_path(git: &Git, vault: &Path) -> Result<PathBuf, String> {
    Ok(vault.join(git.ok(vault, args!["rev-parse", "--git-path", git::MERGE_NOTE])?.text()))
}

fn write(path: &Path, note: &Note) -> Result<(), String> {
    let bytes = serde_json::to_vec(note).map_err(|e| e.to_string())?;
    crate::fsutil::write_atomic(path, &bytes).map_err(|e| format!("could not write {}: {e}", path.display()))
}

/// A merge of the sync left its note: [`recover`] may write files (PERF-086). A note that cannot be looked for counts as there.
pub(crate) fn pending(git: &Git, vault: &Path) -> Result<bool, String> {
    Ok(note_path(git, vault)?.try_exists().unwrap_or(true))
}

/// Before the sync's merge or fast-forward of `theirs` into `ours`. `released` are the names of the files the sync is about to remove for the merge (SYNC-143): written down first, so a cut-off puts them back.
pub(crate) fn begin(git: &Git, vault: &Path, ours: &str, theirs: &str, kept: &[(PathBuf, PathBuf)], released: &[PathBuf]) -> Result<(), String> {
    note_call(git, vault, (ours, theirs), Call::Merge, kept, released)
}

/// The note of a fast-forward (SYNC-200): it writes the incoming files as they are.
pub(crate) fn begin_ff(git: &Git, vault: &Path, ours: &str, theirs: &str, kept: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    note_call(git, vault, (ours, theirs), Call::Exact, kept, &[])
}

fn note_call(git: &Git, vault: &Path, (ours, theirs): (&str, &str), call: Call, kept: &[(PathBuf, PathBuf)], released: &[PathBuf]) -> Result<(), String> {
    let path = note_path(git, vault)?;
    let (text, raw): (Vec<_>, Vec<_>) = kept.iter().cloned().partition(|(file, copy)| file.to_str().is_some() && copy.to_str().is_some());
    let kept_raw = raw.iter().map(|(file, copy)| (names::raw_bytes(file), names::raw_bytes(copy))).collect();
    let released = released.iter().map(|p| names::raw_bytes(p)).collect();
    let before = Before::look(git, vault, ours, theirs, call)?;
    write(&path, &Note { ours: ours.into(), theirs: theirs.into(), kept: text, kept_raw, released, before })
}

/// The merge or fast-forward failed and no merge is going: what git changed is put back at once (SYNC-200). The note goes only when all is right; else it stays
/// (no commit until it has been done) and the error says which file. Texts with markers that were put away are in `saved`, also when it fails.
pub(crate) fn put_right(tree: &TreeGuard, git: &Git, vault: &Path, stamp: &str, saved: &mut Saved) -> Result<(), String> {
    let path = note_path(git, vault)?;
    let bytes = crate::fsutil::read(&path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let mut note = serde_json::from_slice::<Note>(&bytes).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    undo_partial(tree, git, vault, stamp, &mut note, &path, saved)?;
    end(git, vault)
}

/// [`Before::put_back`] and the files removed before the merge; the note keeps what is still missing when it cannot finish.
fn undo_partial(tree: &TreeGuard, git: &Git, vault: &Path, stamp: &str, note: &mut Note, path: &Path, saved: &mut Saved) -> Result<(), String> {
    let kept = note.kept_pairs()?;
    let released = note.released_paths()?;
    let ours = note.ours.clone();
    if let Err(e) = note.before.put_back(tree, &At { git, vault, ours: &ours, stamp }, (&kept, &released), saved) {
        write(path, note)?;
        return Err(e);
    }
    Ok(())
}

/// A call of the sync that never became a merge (`HEAD` is where the note says, no `MERGE_HEAD`): the files are put back and the note goes.
fn settle(tree: &TreeGuard, git: &Git, vault: &Path, stamp: &str, note: &mut Note, path: &Path) -> Result<Saved, String> {
    let mut saved = Saved::default();
    let done = (|| {
        undo_partial(tree, git, vault, stamp, note, path, &mut saved)?;
        let may = |rel: &Path| note.before.may_mark(git, vault, &note.ours, rel);
        incoming::restore_marker_files_where(tree, git, vault, stamp, &may, &mut saved)?;
        incoming::restore_kept(vault, &note.kept_pairs()?)?;
        // SYNC-143: the merge never started (or stopped before it touched anything): the file that was removed for it is written again
        same_name::write_missing(git, vault, &note.released_paths()?)?;
        end(git, vault)
    })();
    match done {
        Ok(()) => Ok(saved),
        Err(e) => Err(saved.told(e)),
    }
}

/// [`settle`] for a caller that holds the tree lock and runs without a sync (the history snapshot, SYNC-200): only what never became a merge; a merge that is going,
/// or a `HEAD` that moved on, is left to the sync.
fn unstarted(tree: &TreeGuard, git: &Git, vault: &Path, stamp: &str) -> Result<Saved, String> {
    let path = note_path(git, vault)?;
    let Ok(bytes) = crate::fsutil::read(&path) else { return Ok(Saved::default()) };
    let Ok(mut note) = serde_json::from_slice::<Note>(&bytes) else { return Ok(Saved::default()) };
    let merge_head = vault.join(git.ok(vault, args!["rev-parse", "--git-path", "MERGE_HEAD"])?.text());
    if merge_head.exists() || rev(git, vault, "HEAD")?.as_deref() != Some(note.ours.as_str()) {
        return Ok(Saved::default());
    }
    settle(tree, git, vault, stamp, &mut note, &path)
}

/// What a call of the sync that did not finish left is put right without a sync (SYNC-200): for the history snapshot, which may be the only thing that runs (sync switched
/// off). It needs no network. A merge or a rebase that is going is left to the sync. The caller holds the tree lock.
pub(crate) fn put_right_left_over(tree: &TreeGuard, git: &Git, vault: &Path, stamp: &str) -> Result<Saved, String> {
    let mut saved = unstarted(tree, git, vault, stamp)?;
    let repo = crate::git::history::Repo { git: git.clone(), vault: vault.to_path_buf(), git_dir: None };
    let more = crate::git::purge::unstarted(&repo, tree, stamp)?;
    saved.copies.extend(more.copies);
    saved.shelved.extend(more.shelved);
    Ok(saved)
}

/// The merge is committed or undone.
pub(crate) fn end(git: &Git, vault: &Path) -> Result<(), String> {
    let path = note_path(git, vault)?;
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("could not remove {}: {e}", path.display())),
        _ => Ok(()),
    }
}

/// Undo a merge of the sync that was cut off, if there is one (see the module). The tree lock is taken here, only when there is something to undo.
pub(crate) fn recover(git: &Git, vault: &Path, opts: &Options, tree: &TreeLock) -> Result<Saved, String> {
    let path = note_path(git, vault)?;
    let Ok(bytes) = crate::fsutil::read(&path) else { return Ok(Saved::default()) };
    let Ok(mut note) = serde_json::from_slice::<Note>(&bytes) else {
        end(git, vault)?;
        return Ok(Saved::default());
    };
    // (read before anything is undone: a name that cannot be read here is an error then, not after the reset)
    let kept = note.kept_pairs()?;
    let released = note.released_paths()?;
    let merge_head = vault.join(git.ok(vault, args!["rev-parse", "--git-path", "MERGE_HEAD"])?.text());
    let going = crate::fsutil::read_to_string(&merge_head).ok().map(|t| t.trim().to_string());
    let head = rev(git, vault, "HEAD")?;
    let at_ours = head.as_deref() == Some(note.ours.as_str());
    if going.as_deref() == Some(note.theirs.as_str()) && at_ours {
        let held_tree = tree.hold();
        // 1. everything the person may have written is on disk as a copy, and checked, before anything is undone
        let saved = incoming::save_edits(git, vault, &opts.stamp, &[note.theirs.as_str()], Some((note.ours.as_str(), note.theirs.as_str())))?;
        // (and what only the staging area holds as a commit, SYNC-153)
        crate::git::staged::keep(&held_tree, git, vault, &[])?;
        // 2. then the tree goes back to the local commit
        let undo = git.run(vault, args!["reset", "--hard", "--quiet", note.ours])?;
        if !undo.ok || merge_head.exists() {
            return Err(format!("a merge of the sync was cut off and git could not undo it: {}; your texts are kept as copies; run `git reset --hard` in the vault folder", undo.stderr));
        }
        incoming::restore_kept(vault, &kept)?;
        // SYNC-143: the one file that was removed for the merge (the reset writes a missing file again; this is for a git that did not)
        same_name::write_missing(git, vault, &released)?;
        end(git, vault)?;
        return Ok(saved);
    }
    if going.is_none() && at_ours {
        let held = tree.hold();
        return settle(&held, git, vault, &opts.stamp, &mut note, &path);
    }
    tracing::info!("the note of a merge is stale: the merge is done, or it is not ours");
    end(git, vault)?;
    Ok(Saved::default())
}
