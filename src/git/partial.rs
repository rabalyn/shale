//! A git call that writes the working tree and does not finish (SYNC-200, #1582): a merge, a fast-forward, a rebase or a hard reset that cannot write one file (a
//! failing filter, a full disk, a locked file) or is ended in the middle leaves files removed or replaced while `HEAD` stands where it was, and with no
//! `MERGE_HEAD`. A commit of the whole tree would then record the missing files as deleted. [`Before`] is what was seen right before such a call; it goes into
//! the note of that call, and [`Before::put_back`] puts back what git changed, and nothing else.

use super::incoming::{self, has_markers};
use super::{names, Git, TreeGuard};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(AsRef::<OsStr>::as_ref(&$a)),*] };
}

/// The paths a call may write, and what of them was not as `HEAD` has it before the call. Names are bytes (SYNC-140).
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Before {
    /// The trees (or commits) whose files the call writes.
    targets: Vec<String>,
    /// Every path that differs between `HEAD` and what comes in.
    paths: Vec<Vec<u8>>,
    /// Paths of `HEAD` that had no file.
    missing: Vec<Vec<u8>>,
    /// Paths of `HEAD` whose file held something else.
    changed: Vec<Vec<u8>>,
    /// Paths `HEAD` does not have that had a file already.
    present: Vec<Vec<u8>>,
    /// After an attempt to put back that did not finish: the paths that still had no file then. A file that is missing later and is not in it was deleted by a person.
    gone: Option<Vec<Vec<u8>>>,
}

impl Before {
    /// Look at the vault before a call that takes `ours` (`HEAD`) to `theirs`; `merged` is what a merge of both writes, if git can say.
    pub(crate) fn look(git: &Git, vault: &Path, ours: &str, theirs: &str, merged: Option<String>) -> Result<Before, String> {
        let list = |args: &[&OsStr]| -> Result<Vec<PathBuf>, String> { names::paths(&git.ok(vault, args)?.stdout) };
        let paths = list(args!["diff", "--name-only", "-z", "--no-renames", ours, theirs])?;
        let dirty: BTreeSet<PathBuf> = list(args!["diff", "--name-only", "-z", "--no-renames", ours])?.into_iter().collect();
        let known = incoming::tree_entries(git, vault, ours)?;
        let mut before = Before { targets: std::iter::once(theirs.to_string()).chain(merged).collect(), ..Before::default() };
        for rel in paths {
            let there = std::fs::symlink_metadata(vault.join(&rel)).is_ok();
            let bytes = names::raw_bytes(&rel);
            match (known.contains_key(&rel), there) {
                (true, false) => before.missing.push(bytes.clone()),
                (true, true) if dirty.contains(&rel) => before.changed.push(bytes.clone()),
                (false, true) => before.present.push(bytes.clone()),
                _ => {}
            }
            before.paths.push(bytes);
        }
        Ok(before)
    }

    /// Put back what the call changed, `HEAD` being `ours` still: a file that holds the incoming text (or a part of it, or markers) gets `HEAD`'s again, a file that is
    /// missing comes back, a new file of the incoming side goes. A file that holds anything else is a person's or a program's edit and is left as it is, as is a file
    /// that was missing or changed before the call. `spared` are names that are put back elsewhere (SYNC-143). An error names the first file that could not be put back;
    /// the note must stay then, and nothing may be committed. The caller holds the tree lock.
    pub(crate) fn put_back(&mut self, tree: &TreeGuard, git: &Git, vault: &Path, ours: &str, stamp: &str, (kept, spared): (&[(PathBuf, PathBuf)], &[PathBuf])) -> Result<(), String> {
        tree.covers(vault).map_err(|e| e.to_string())?;
        let known = incoming::tree_entries(git, vault, ours)?;
        let set = |list: &[Vec<u8>]| -> Result<BTreeSet<PathBuf>, String> { list.iter().map(|b| names::path_of(b)).collect() };
        let (missing, changed, present) = (set(&self.missing)?, set(&self.changed)?, set(&self.present)?);
        let gone = self.gone.as_deref().map(set).transpose()?;
        let paths: Vec<PathBuf> = self.paths.iter().map(|b| names::path_of(b)).collect::<Result<_, _>>()?;
        let mut failed: Vec<(PathBuf, String)> = vec![];
        // new files first: one of them may stand where a folder or file of `HEAD` must come back
        let (old, new): (Vec<_>, Vec<_>) = paths.iter().filter(|p| !spared.contains(p)).partition(|p| known.contains_key(*p));
        for rel in new {
            if let Err(e) = self.put_back_new(tree, git, vault, rel, present.contains(rel), kept) {
                failed.push((rel.clone(), e));
            }
        }
        for rel in old {
            let Some((mode, oid)) = known.get(rel) else { continue };
            let deleted_by_a_person = gone.as_ref().is_some_and(|g| !g.contains(rel));
            let abs = vault.join(rel);
            let done = match std::fs::symlink_metadata(&abs) {
                Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => {
                    if missing.contains(rel) || deleted_by_a_person {
                        Ok(())
                    } else {
                        bring_back(tree, git, vault, (ours, mode), rel)
                    }
                }
                Err(e) => Err(e.to_string()),
                Ok(m) if m.is_dir() => std::fs::remove_dir(&abs).map_err(|e| format!("a folder stands in its place: {e}")).and_then(|()| bring_back(tree, git, vault, (ours, mode), rel)),
                Ok(m) if m.is_file() && !changed.contains(rel) && !missing.contains(rel) => self.restore_text(tree, git, vault, (ours, oid), rel, stamp),
                Ok(_) => Ok(()),
            };
            if let Err(e) = done {
                failed.push((rel.clone(), e));
            }
        }
        let still_gone = paths.iter().filter(|p| known.contains_key(*p) && !missing.contains(*p) && std::fs::symlink_metadata(vault.join(p)).is_err());
        self.gone = Some(still_gone.filter(|p| gone.as_ref().is_none_or(|g| g.contains(*p))).map(|p| names::raw_bytes(p)).collect());
        match failed.first() {
            None => Ok(()),
            Some((rel, why)) => Err(format!("a pull did not finish and “{}” could not be put back ({why}; {} file(s) in all). Nothing is committed until it can be; the next sync tries again", names::show(rel), failed.len())),
        }
    }

    /// Whether `now`, the file `rel`, holds what the call writes there, whole or cut off.
    fn writes(&self, git: &Git, vault: &Path, rel: &Path, now: &[u8]) -> Result<bool, String> {
        for target in &self.targets {
            let spec = names::rev_path(target, rel);
            let entry = git.run(vault, args!["rev-parse", "--verify", "--quiet", spec])?;
            if !entry.ok {
                continue;
            }
            // as git reads the file (the clean filter and the line endings), and as git writes it (the smudge filter)
            if git.run(vault, args!["hash-object", names::arg(rel)])?.text() == entry.text() {
                return Ok(true);
            }
            let written = git.run(vault, args!["cat-file", "--filters", spec])?;
            if written.ok && written.stdout.starts_with(now) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn put_back_new(&self, tree: &TreeGuard, git: &Git, vault: &Path, rel: &Path, was_there: bool, kept: &[(PathBuf, PathBuf)]) -> Result<(), String> {
        let abs = vault.join(rel);
        if !std::fs::symlink_metadata(&abs).is_ok_and(|m| m.is_file()) {
            return Ok(());
        }
        let now = incoming::read_plain(vault, rel)?;
        if !self.writes(git, vault, rel, &now)? {
            return Ok(());
        }
        if was_there {
            // an ignored file of this device that git replaced (SYNC-121): its text comes back from the copy
            if let Some((_, copy)) = kept.iter().find(|(file, _)| file == rel) {
                let mine = incoming::read_plain(vault, copy)?;
                crate::vault::replace_file_bytes(tree, vault, rel, &now, &mine).map_err(|e| e.to_string())?;
            }
            return Ok(());
        }
        let abs = crate::vault::write_path(vault, &abs).map_err(|e| e.to_string())?;
        std::fs::remove_file(&abs).map_err(|e| e.to_string())?;
        let mut folder = rel.parent();
        while let Some(f) = folder.filter(|f| !f.as_os_str().is_empty()) {
            if std::fs::remove_dir(vault.join(f)).is_err() {
                break;
            }
            folder = f.parent();
        }
        Ok(())
    }

    fn restore_text(&self, tree: &TreeGuard, git: &Git, vault: &Path, (ours, oid): (&str, &str), rel: &Path, stamp: &str) -> Result<(), String> {
        if git.run(vault, args!["hash-object", names::arg(rel)])?.text() == oid {
            return Ok(());
        }
        let now = incoming::read_plain(vault, rel)?;
        let marked = has_markers(&now);
        if !marked && !self.writes(git, vault, rel, &now)? {
            return Ok(());
        }
        let head = git.ok(vault, args!["cat-file", "--filters", names::rev_path(ours, rel)])?.stdout;
        if now == head {
            return Ok(());
        }
        if marked {
            // markers may hold typed text too
            incoming::shelve(git, vault, stamp, rel, &now)?;
        }
        crate::vault::replace_file_bytes(tree, vault, rel, &now, &head).map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// The missing file `rel` again, as `ours` has it. Never over anything.
fn bring_back(tree: &TreeGuard, git: &Git, vault: &Path, (ours, mode): (&str, &str), rel: &Path) -> Result<(), String> {
    tree.covers(vault).map_err(|e| e.to_string())?;
    let abs = crate::vault::write_path(vault, &vault.join(rel)).map_err(|e| e.to_string())?;
    if let Some(parent) = abs.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if mode == "120000" {
        git.ok(vault, args!["checkout", "--quiet", ours, "--", names::literal(rel)])?;
        return Ok(());
    }
    let bytes = git.ok(vault, args!["cat-file", "--filters", names::rev_path(ours, rel)])?.stdout;
    crate::fsutil::create_new(&abs, &bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    if mode == "100755" {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&abs, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    Ok(())
}
