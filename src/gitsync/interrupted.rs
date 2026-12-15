//! A merge of the sync that was cut off (#1381, SYNC-124): the window was closed or the program died between git's merge
//! and the commit that settles it, so the notes show `<<<<<<<` and every later sync refused ("git is in the middle of a merge").
//!
//! Before the sync merges it writes a note into the git folder (`shale-merge.json`: the two commits); it removes it when the merge
//! is committed or undone. The next sync that finds the note **and** that merge still going (the `MERGE_HEAD` is the note's
//! commit) undoes it with `git merge --abort`, after it saved what the person may have changed since: a file whose text is
//! neither the local commit's, nor the remote's, nor what git staged becomes a conflict copy next to it, and a file with conflict
//! markers (git's own output, which no copy in the vault may hold) goes to `<git folder>/shale-recovered/<stamp>/<path>`.
//! Then the sync goes on and merges again. A merge the person started with git by hand has no note and is left alone (SYNC-005).

use crate::git::{self, rev, Git, Options, TreeLock};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(AsRef::<OsStr>::as_ref(&$a)),*] };
}

/// The note, in the git folder.
const NOTE: &str = "shale-merge.json";

#[derive(Serialize, Deserialize)]
struct Note {
    ours: String,
    theirs: String,
}

fn note_path(git: &Git, vault: &Path) -> Result<PathBuf, String> {
    Ok(vault.join(git.ok(vault, args!["rev-parse", "--git-path", NOTE])?.text()))
}

/// Before the sync's merge of `theirs` into `ours`.
pub(super) fn begin(git: &Git, vault: &Path, ours: &str, theirs: &str) -> Result<(), String> {
    let path = note_path(git, vault)?;
    let bytes = serde_json::to_vec(&Note { ours: ours.into(), theirs: theirs.into() }).map_err(|e| e.to_string())?;
    crate::fsutil::write_atomic(&path, &bytes).map_err(|e| format!("could not write {}: {e}", path.display()))
}

/// The merge is committed or undone.
pub(super) fn end(git: &Git, vault: &Path) -> Result<(), String> {
    let path = note_path(git, vault)?;
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("could not remove {}: {e}", path.display())),
        _ => Ok(()),
    }
}

fn names(bytes: &[u8]) -> Vec<String> {
    bytes.split(|b| *b == 0).map(|s| String::from_utf8_lossy(s).into_owned()).filter(|s| !s.is_empty()).collect()
}

/// A text with git's conflict markers (a line `<<<<<<< ` and a line `>>>>>>> `).
fn has_markers(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    text.lines().any(|l| l.starts_with("<<<<<<< ")) && text.lines().any(|l| l.starts_with(">>>>>>> "))
}

/// The text of `spec` (`HEAD:path`, `<commit>:path`, `:0:path`), None when git has none.
fn blob(git: &Git, vault: &Path, spec: &str) -> Result<Option<Vec<u8>>, String> {
    let o = git.run(vault, args!["rev-parse", "--verify", "--quiet", spec])?;
    if !o.ok {
        return Ok(None);
    }
    Ok(Some(git.ok(vault, args!["cat-file", "blob", o.text()])?.stdout))
}

/// Undo a merge of the sync that was cut off, if there is one. Returns (file, copy) of the copies it made for what changed
/// since. The tree lock is taken here, only when there is something to undo.
pub(super) fn recover(git: &Git, vault: &Path, opts: &Options, tree: &TreeLock) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let path = note_path(git, vault)?;
    let Ok(bytes) = std::fs::read(&path) else { return Ok(vec![]) };
    let stale = |why: &str| -> Result<Vec<(PathBuf, PathBuf)>, String> {
        tracing::info!("the note of a merge is stale: {why}");
        end(git, vault)?;
        Ok(vec![])
    };
    let Ok(note) = serde_json::from_slice::<Note>(&bytes) else { return stale("not readable") };
    let merge_head = vault.join(git.ok(vault, args!["rev-parse", "--git-path", "MERGE_HEAD"])?.text());
    let going = std::fs::read_to_string(&merge_head).ok().map(|t| t.trim().to_string());
    if going.as_deref() != Some(note.theirs.as_str()) || rev(git, vault, "HEAD")?.as_deref() != Some(note.ours.as_str()) {
        return stale("the merge is done, or it is not ours");
    }
    let _tree = tree.hold();
    // what the person may have written since: text that is neither of the two commits nor what git staged
    let mut candidates = names(&git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", "HEAD"])?.stdout);
    candidates.extend(names(&git.ok(vault, args!["diff", "--name-only", "-z", "--diff-filter=U"])?.stdout));
    let candidates: BTreeSet<String> = candidates.into_iter().collect();
    let mut keep: Vec<(String, Vec<u8>)> = vec![];
    let mut stash: Vec<(String, Vec<u8>)> = vec![];
    for rel in candidates {
        let abs = vault.join(&rel);
        if !std::fs::symlink_metadata(&abs).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let Ok(now) = crate::fsutil::read(&abs) else { continue };
        let mut known = false;
        for spec in [format!("HEAD:{rel}"), format!("{}:{rel}", note.theirs), format!(":0:{rel}")] {
            if blob(git, vault, &spec)?.as_deref() == Some(now.as_slice()) {
                known = true;
                break;
            }
        }
        if known {
            continue;
        }
        if has_markers(&now) {
            stash.push((rel, now));
        } else {
            keep.push((rel, now));
        }
    }
    // git's own text with markers is kept in the git folder, never in the vault
    if !stash.is_empty() {
        let dir = PathBuf::from(git.ok(vault, args!["rev-parse", "--absolute-git-dir"])?.text()).join("shale-recovered").join(opts.stamp.replace([' ', ':', '/', '\\'], "-"));
        for (rel, bytes) in &stash {
            let dest = dir.join(rel);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("could not make {}: {e}", parent.display()))?;
            }
            crate::fsutil::write_atomic(&dest, bytes).map_err(|e| format!("could not keep “{rel}” with its markers: {e}"))?;
        }
    }
    let undo = git.run(vault, args!["merge", "--abort"])?;
    if !undo.ok || merge_head.exists() {
        return Err(format!("a merge of the sync was cut off and git could not undo it: {}; run `git merge --abort` in the vault folder", undo.stderr));
    }
    end(git, vault)?;
    // a text of the person that the undo took out of its file is a copy next to it
    let mut made: Vec<(PathBuf, PathBuf)> = vec![];
    for (rel, bytes) in keep {
        if crate::fsutil::read(vault.join(&rel)).ok().as_deref() == Some(bytes.as_slice()) {
            continue;
        }
        let copy = git::conflict_name(Path::new(&rel), &opts.stamp, |p| std::fs::symlink_metadata(vault.join(p)).is_ok() || made.iter().any(|(_, c)| c == p));
        let copy_abs = crate::vault::write_path(vault, &vault.join(&copy)).map_err(|e| e.to_string())?;
        if let Some(parent) = copy_abs.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("could not make {}: {e}", parent.display()))?;
        }
        crate::fsutil::create_new(&copy_abs, &bytes).map_err(|e| format!("could not keep your changes of “{rel}” as a copy: {e}"))?;
        made.push((PathBuf::from(rel), copy));
    }
    Ok(made)
}
