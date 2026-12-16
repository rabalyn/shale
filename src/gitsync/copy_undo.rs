//! The conflict copies of the sync's merge that an undo must not delete (#1432, SYNC-123, SYNC-120).
//!
//! `resolve` keeps a person's edit as a conflict copy and then runs `git add` on it. A new file that is in git's index and not in `HEAD` is a file that git deletes from the
//! disk when it undoes a merge: `git merge --abort` does (measured, git 2.56), and so does `git reset --keep` of a merge that was committed with the copy in it. So the copy that
//! holds an edit, kept nowhere else, would be gone. Both undos therefore take the copies out of the index first (`git rm --cached -f`: the copy stays on the disk as an
//! untracked file, which the next sync commits), and **show** that, by looking at git and at the disk, before they undo anything:
//!
//! - [`keep_out_of_abort`], before `merge --abort` of a merge that `resolve` could not finish: no copy is in the index, none is in `HEAD` (the abort would bring `HEAD`'s text
//!   over it), each is still a plain file;
//! - [`undo_commit`], instead of a bare `reset --keep <local>` after the merge was committed: the files that the merge commit has and neither side has are the copies; they are taken
//!   out of the index, the merge commit is amended (`commit --amend --no-edit`) so that it lacks them, and only then is the tree reset.
//!
//! Anything that cannot be shown, or a failing git call, is an error that says what happened, and nothing is undone. A bare `git rm --cached` before `reset --keep` would make
//! the reset fail (exit 128), which is why the commit is amended first.

use crate::git::{commit, Git};
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(AsRef::<OsStr>::as_ref(&$a)),*] };
}

/// How many paths one git call gets.
const CHUNK: usize = 100;

fn names(bytes: &[u8]) -> Vec<String> {
    bytes.split(|b| *b == 0).map(|s| String::from_utf8_lossy(s).trim_start_matches('\n').to_string()).filter(|s| !s.is_empty()).collect()
}

/// `git <words> -- :(literal)<copy>…` for one chunk of copies.
fn with_specs(words: &[&str], copies: &[PathBuf]) -> Vec<OsString> {
    let mut a: Vec<OsString> = words.iter().map(OsString::from).collect();
    a.push(OsString::from("--"));
    a.extend(copies.iter().map(|c| OsString::from(format!(":(literal){}", crate::vault::rel_to_string(c)))));
    a
}

fn run_ok(git: &Git, vault: &Path, a: &[OsString]) -> Result<Vec<u8>, String> {
    let a: Vec<&OsStr> = a.iter().map(OsString::as_os_str).collect();
    Ok(git.ok(vault, &a)?.stdout)
}

/// Take every one of `copies` out of git's index; the files stay on the disk, even a copy that was edited after `git add` (`-f`).
fn take_out(git: &Git, vault: &Path, copies: &[PathBuf]) -> Result<(), String> {
    for chunk in copies.chunks(CHUNK) {
        run_ok(git, vault, &with_specs(&["rm", "--cached", "-f", "--quiet", "--ignore-unmatch"], chunk)).map_err(|e| format!("could not take the conflict copies out of git's index: {e}"))?;
    }
    Ok(())
}

/// Is `copy` a path of `HEAD`'s tree? (`ls-tree`: it says nothing for a path that is not there and fails for any other reason, so a failing git is never read as "not in HEAD".)
fn in_head(git: &Git, vault: &Path, copy: &Path) -> Result<bool, String> {
    let rel = crate::vault::rel_to_string(copy);
    if rel.starts_with(':') {
        return Err(format!("“{rel}” starts with a colon, and git cannot be asked about it literally"));
    }
    let listed = git.ok(vault, args!["ls-tree", "-z", "--name-only", "HEAD", "--", rel]).map_err(|e| format!("could not ask git whether “{rel}” is in the last commit: {e}"))?;
    Ok(!listed.stdout.is_empty())
}

/// None of `copies` is listed by `git ls-files` (literal paths), and each is a plain file on the disk.
fn out_of_index(git: &Git, vault: &Path, copies: &[PathBuf]) -> Result<(), String> {
    for chunk in copies.chunks(CHUNK) {
        let listed = run_ok(git, vault, &with_specs(&["ls-files", "-z"], chunk))?;
        if let Some(first) = names(&listed).first() {
            return Err(format!("the conflict copy “{first}” is still in git's index"));
        }
    }
    on_disk(vault, copies)
}

/// Each of `copies` is a plain file on the disk (not a link, not a folder, not gone).
fn on_disk(vault: &Path, copies: &[PathBuf]) -> Result<(), String> {
    for copy in copies {
        match std::fs::symlink_metadata(vault.join(copy)) {
            Ok(m) if m.is_file() => {}
            Ok(_) => return Err(format!("the conflict copy “{}” is no plain file any more", crate::vault::rel_to_string(copy))),
            Err(e) => return Err(format!("could not look at the conflict copy “{}”: {e}", crate::vault::rel_to_string(copy))),
        }
    }
    Ok(())
}

/// Before `git merge --abort` of a merge that `resolve` could not finish (the commit did not go through, `MERGE_HEAD` is still there): `fresh` are the copies made in this run, `reused`
/// the copies of our side that an earlier try made. The abort deletes a file that is in the index and not in `HEAD`, so every copy that is not in `HEAD` (every one of `fresh`, and a
/// reused one that the sync did not commit yet) is taken out of the index, and then it is shown that none is listed by `git ls-files`, none is in `HEAD` (the abort would put
/// `HEAD`'s text over it) and each is a plain file. A reused copy that is in `HEAD` is left alone: it holds our side's text, which the abort leaves where it is. An error means:
/// do not abort, and leave the merge and its note for the next sync (`interrupted::recover`).
pub(super) fn keep_out_of_abort(git: &Git, vault: &Path, fresh: &[PathBuf], reused: &[PathBuf]) -> Result<(), String> {
    let mut mine: Vec<PathBuf> = fresh.to_vec();
    for copy in reused {
        if !in_head(git, vault, copy)? {
            mine.push(copy.clone());
        }
    }
    if mine.is_empty() {
        return Ok(());
    }
    take_out(git, vault, &mine)?;
    out_of_index(git, vault, &mine)?;
    for copy in &mine {
        if in_head(git, vault, copy)? {
            return Err(format!("the conflict copy “{}” is in the last commit, and the undo would put the commit's text over it", crate::vault::rel_to_string(copy)));
        }
    }
    Ok(())
}

/// The files that the commit `new` (the merge of `local` and `theirs`) has and neither `local` nor `theirs` has: the conflict copies that `resolve` made.
fn made_by_the_merge(git: &Git, vault: &Path, local: &str, theirs: &str, new: &str) -> Result<Vec<PathBuf>, String> {
    let added = |base: &str| -> Result<BTreeSet<String>, String> { Ok(names(&git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", "--diff-filter=A", base, new])?.stdout).into_iter().collect()) };
    let (a, b) = (added(local)?, added(theirs)?);
    Ok(a.intersection(&b).map(PathBuf::from).collect())
}

/// Undo the merge commit `new` of `local` and `theirs` (`git reset --keep <local>`) without deleting the conflict copies it holds (SYNC-120, #1432). A bare reset deletes them from the
/// disk (they are in the commit and not in `local`), also the copy of an edit that is kept nowhere else. So: the copies (see `made_by_the_merge`) are shown to be plain files, taken out
/// of the index, the merge commit is amended so that it lacks them (`reset --keep` fails when they are only out of the index), and it is shown again that none is in the index or in
/// `HEAD` and each is a plain file. Only then is the tree reset; the copies stay as untracked files, which the next sync commits. An error says what happened and nothing is reset.
pub(super) fn undo_commit(git: &Git, vault: &Path, ident: &[String], local: &str, theirs: &str, new: &str) -> Result<(), String> {
    let copies = made_by_the_merge(git, vault, local, theirs, new)?;
    if !copies.is_empty() {
        let names_of = || copies.iter().map(|c| crate::vault::rel_to_string(c)).collect::<Vec<_>>().join(", ");
        on_disk(vault, &copies).map_err(|e| format!("the merge was not undone, so that no conflict copy is lost ({e})"))?;
        take_out(git, vault, &copies).map_err(|e| format!("the merge was not undone, so that no conflict copy is lost ({e})"))?;
        out_of_index(git, vault, &copies).map_err(|e| format!("the merge was not undone, so that no conflict copy is lost ({e})"))?;
        commit(git, vault, ident, &["commit", "--amend", "--no-edit", "--quiet"])
            .map_err(|e| format!("the merge was not undone, so that no conflict copy is lost; the copies {} were taken out of git's index but the merge commit could not be amended ({e})", names_of()))?;
        out_of_index(git, vault, &copies)?;
        for copy in &copies {
            if in_head(git, vault, copy)? {
                return Err(format!("the merge was not undone: the conflict copy “{}” is still in the merge commit", crate::vault::rel_to_string(copy)));
            }
        }
    }
    git.ok(vault, args!["reset", "--keep", "--quiet", local])?;
    Ok(())
}
