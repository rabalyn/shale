//! A git call that writes the working tree and does not finish (SYNC-200, #1582): a merge, a fast-forward, a rebase or a hard reset that cannot write one file (a
//! failing filter, a full disk, a locked file) or is ended in the middle leaves files removed or replaced while `HEAD` stands where it was, and with no
//! `MERGE_HEAD`. A commit of the whole tree would then record the missing files as deleted. [`Before`] is what was seen right before such a call; it goes into
//! the note of that call, and [`Before::put_back`] puts back what git changed, and nothing else.

use super::incoming::{self, has_markers, Saved};
use super::{names, Git, TreeGuard};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(AsRef::<OsStr>::as_ref(&$a)),*] };
}

/// What kind of call writes the files: it says what git can leave behind.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Call {
    /// A merge: it writes the merged tree, markers included.
    Merge,
    /// A fast-forward or a hard reset: it writes the incoming commit as it is and never a marker of its own.
    Exact,
    /// A rebase: it writes the commit it goes to and then replays ours.
    Rebase,
}

/// The vault a put-back works in (the tree lock is passed beside it): `ours` is `HEAD`, `stamp` names what is kept.
pub(crate) struct At<'a> {
    pub git: &'a Git,
    pub vault: &'a Path,
    pub ours: &'a str,
    pub stamp: &'a str,
}

/// The paths a call may write, and what of them was not as `HEAD` has it before the call. Names are bytes (SYNC-140).
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Before {
    /// The trees (or commits) whose files the call writes.
    targets: Vec<String>,
    /// What a merge of both gives, if git can say: only where it has markers can the call have left some.
    #[serde(default)]
    merged: Option<String>,
    /// The call never writes a conflict marker of its own.
    #[serde(default)]
    exact: bool,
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
    /// Look at the vault before the `call` that takes `ours` (`HEAD`) to `theirs`.
    pub(crate) fn look(git: &Git, vault: &Path, ours: &str, theirs: &str, call: Call) -> Result<Before, String> {
        // (git labels the sides of a conflict "HEAD" and the commit it was given)
        let merged = if call == Call::Exact { None } else { incoming::merge_result_tree(git, vault, "HEAD", theirs)? };
        let targets = match call {
            Call::Merge => vec![merged.clone().unwrap_or_else(|| theirs.to_string())],
            Call::Exact => vec![theirs.to_string()],
            Call::Rebase => std::iter::once(theirs.to_string()).chain(merged.clone()).collect(),
        };
        let list = |args: &[&OsStr]| -> Result<Vec<PathBuf>, String> { names::paths(&git.ok(vault, args)?.stdout) };
        let paths = list(args!["diff", "--name-only", "-z", "--no-renames", ours, theirs])?;
        let dirty: BTreeSet<PathBuf> = list(args!["diff", "--name-only", "-z", "--no-renames", ours])?.into_iter().collect();
        let known = incoming::tree_entries(git, vault, ours)?;
        let mut before = Before { targets, merged, exact: call == Call::Exact, ..Before::default() };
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

    /// Whether a text with markers in `rel` can be what the call left: never where `HEAD` has markers itself, and only where the merged tree, if known, has them.
    pub(crate) fn may_mark(&self, git: &Git, vault: &Path, ours: &str, rel: &Path) -> Result<bool, String> {
        let marked = |tree: &str| incoming::blob(git, vault, &names::rev_path(tree, rel)).map(|b| b.is_some_and(|b| has_markers(&b)));
        if self.exact || marked(ours)? {
            return Ok(false);
        }
        match &self.merged {
            Some(merged) => marked(merged),
            None => Ok(true),
        }
    }

    /// Put back what the call changed, `HEAD` being `ours` still: a file that holds the incoming text (or a part of it, or markers) gets `HEAD`'s again, a file that is
    /// missing comes back, a new file of the incoming side goes. A file that holds anything else is a person's or a program's edit and is left as it is, as is a file
    /// that was missing or changed before the call. `spared` are names that are put back elsewhere (SYNC-143). An error names the first file that could not be put back;
    /// the note must stay then, and nothing may be committed. The caller holds the tree lock.
    pub(crate) fn put_back(&mut self, tree: &TreeGuard, at: &At, (kept, spared): (&[(PathBuf, PathBuf)], &[PathBuf]), saved: &mut Saved) -> Result<(), String> {
        let &At { git, vault, ours, .. } = at;
        tree.covers(vault).map_err(|e| e.to_string())?;
        let known = incoming::tree_entries(git, vault, ours)?;
        let set = |list: &[Vec<u8>]| -> Result<BTreeSet<PathBuf>, String> { list.iter().map(|b| names::path_of(b)).collect() };
        let (missing, changed, present) = (set(&self.missing)?, set(&self.changed)?, set(&self.present)?);
        let gone = self.gone.as_deref().map(set).transpose()?;
        // a submodule (and what is below it) is its own repository: git writes no file of it in a merge or a reset, and nor does this
        let submodule = |p: &Path| p.ancestors().any(|a| known.get(a).is_some_and(|(mode, _)| mode == "160000"));
        let mut paths: Vec<PathBuf> = self.paths.iter().map(|b| names::path_of(b)).collect::<Result<_, _>>()?;
        paths.retain(|p| !submodule(p));
        let mut failed: Vec<(PathBuf, String)> = vec![];
        // new files first: one of them may stand where a folder or file of `HEAD` must come back
        let (old, new): (Vec<_>, Vec<_>) = paths.iter().filter(|p| !spared.contains(p)).partition(|p| known.contains_key(*p));
        for rel in new {
            if let Err(e) = self.put_back_new(tree, at, rel, present.contains(rel), kept) {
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
                        bring_back(tree, at, mode, rel)
                    }
                }
                Err(e) => Err(e.to_string()),
                Ok(m) if m.is_dir() => std::fs::remove_dir(&abs).map_err(|e| format!("a folder stands in its place: {e}")).and_then(|()| bring_back(tree, at, mode, rel)),
                Ok(m) if m.is_file() && !changed.contains(rel) && !missing.contains(rel) => self.restore_text(tree, at, oid, rel, saved),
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

    /// Whether `now`, the file `rel`, holds what the call writes there, whole or cut off. Where the call writes what `HEAD` has, it writes nothing.
    fn writes(&self, git: &Git, vault: &Path, ours: &str, rel: &Path, now: &[u8]) -> Result<bool, String> {
        let head = git.run(vault, args!["rev-parse", "--verify", "--quiet", names::rev_path(ours, rel)])?;
        for target in &self.targets {
            let spec = names::rev_path(target, rel);
            let entry = git.run(vault, args!["rev-parse", "--verify", "--quiet", spec])?;
            if !entry.ok || (head.ok && entry.text() == head.text()) {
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

    fn put_back_new(&self, tree: &TreeGuard, at: &At, rel: &Path, was_there: bool, kept: &[(PathBuf, PathBuf)]) -> Result<(), String> {
        let &At { git, vault, ours, .. } = at;
        let abs = vault.join(rel);
        if !std::fs::symlink_metadata(&abs).is_ok_and(|m| m.is_file()) {
            return Ok(());
        }
        let now = incoming::read_plain(vault, rel)?;
        if !self.writes(git, vault, ours, rel, &now)? {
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
        // (put aside and compared before it goes: a program may have saved the file since the look above)
        if !crate::fsutil::remove_if_unchanged_in(vault, &abs, &now).map_err(|e| e.to_string())? {
            return Ok(());
        }
        let mut folder = rel.parent();
        while let Some(f) = folder.filter(|f| !f.as_os_str().is_empty()) {
            if std::fs::remove_dir(vault.join(f)).is_err() {
                break;
            }
            folder = f.parent();
        }
        Ok(())
    }

    fn restore_text(&self, tree: &TreeGuard, at: &At, oid: &str, rel: &Path, saved: &mut Saved) -> Result<(), String> {
        let &At { git, vault, ours, stamp } = at;
        if git.run(vault, args!["hash-object", names::arg(rel)])?.text() == oid {
            return Ok(());
        }
        let now = incoming::read_plain(vault, rel)?;
        let marked = has_markers(&now) && self.may_mark(git, vault, ours, rel)?;
        if !marked && !self.writes(git, vault, ours, rel, &now)? {
            return Ok(());
        }
        let head = git.ok(vault, args!["cat-file", "--filters", names::rev_path(ours, rel)])?.stdout;
        if now == head {
            return Ok(());
        }
        if marked {
            // markers may hold typed text too: it is kept in the git folder first, and the person is told where
            return incoming::restore_marked(tree, git, vault, stamp, rel, (now, &head), saved);
        }
        if let crate::vault::BytesWrite::Changed { copy } = crate::vault::replace_file_bytes(tree, vault, rel, &now, &head).map_err(|e| e.to_string())? {
            saved.copies.extend(copy.map(|c| (rel.to_path_buf(), c)));
        }
        Ok(())
    }
}

/// The missing file `rel` again, as `ours` has it. Never over anything.
fn bring_back(tree: &TreeGuard, at: &At, mode: &str, rel: &Path) -> Result<(), String> {
    let &At { git, vault, ours, .. } = at;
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
