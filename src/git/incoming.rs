//! Files of this device that an incoming commit would replace without a word (#1379, SYNC-121).
//!
//! git refuses to overwrite an untracked file that is not ignored, but it replaces an **ignored** one silently, in a
//! fast-forward, a merge, a rebase and a hard reset alike (the addons folder and the address books are ignored by
//! default, SYNC-089). Before the working tree is changed by an incoming commit, [`keep_clashing`] copies every such
//! file whose content differs from the incoming one to a conflict copy next to it. The copy is a new file made with
//! `fsutil::copy_new` (never over anything, never through a link); the original is replaced by git as before.

use super::*;
use std::collections::BTreeSet;

fn names(bytes: &[u8]) -> Vec<String> {
    bytes.split(|b| *b == 0).map(|s| String::from_utf8_lossy(s).trim_start_matches('\n').to_string()).filter(|s| !s.is_empty()).collect()
}

/// The paths the commit `theirs` brings that this device does not track at all (not in `HEAD`).
fn untracked_incoming(git: &Git, vault: &Path, theirs: &str) -> Result<Vec<String>, String> {
    let head = rev(git, vault, "HEAD")?;
    let base = match &head {
        Some(h) => {
            let o = git.run(vault, args!["merge-base", h, theirs])?;
            o.ok.then(|| o.text())
        }
        None => None,
    };
    let listed = match &base {
        Some(b) => git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", "--diff-filter=AM", b, theirs])?,
        None => git.ok(vault, args!["ls-tree", "-r", "--name-only", "-z", theirs])?,
    };
    let incoming = names(&listed.stdout);
    let mut tracked: BTreeSet<String> = BTreeSet::new();
    if head.is_some() {
        for chunk in incoming.chunks(100) {
            let mut a: Vec<OsString> = ["ls-files", "-z", "--"].iter().map(OsString::from).collect();
            a.extend(chunk.iter().map(|p| OsString::from(format!(":(literal){p}"))));
            let a: Vec<&OsStr> = a.iter().map(OsString::as_os_str).collect();
            tracked.extend(names(&git.ok(vault, &a)?.stdout));
        }
    }
    Ok(incoming.into_iter().filter(|p| !tracked.contains(p)).collect())
}

/// Before `theirs` is merged, fast-forwarded to or reset to: every untracked file of this vault at a path `theirs` has
/// with other content is copied to `Name (conflict …).ext` (`stamp` as in SYNC-008). Returns (file, copy) of each.
/// A link, a folder or a file that cannot be read is left to git; the caller holds the tree lock.
pub fn keep_clashing(git: &Git, vault: &Path, stamp: &str, theirs: &str) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut made: Vec<(PathBuf, PathBuf)> = vec![];
    for path in untracked_incoming(git, vault, theirs)? {
        let abs = vault.join(&path);
        if !std::fs::symlink_metadata(&abs).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let Ok(mine) = crate::fsutil::read(&abs) else { continue };
        let blob = git.ok(vault, args!["cat-file", "blob", format!("{theirs}:{path}")])?.stdout;
        if lfs::expand(git, vault, blob) == mine {
            continue;
        }
        let copy = copy_aside(vault, stamp, &path, |p| made.iter().any(|(_, c)| c == p))?;
        made.push((PathBuf::from(&path), copy));
    }
    Ok(made)
}

/// A conflict copy of the file `path` (vault-relative), made with `fsutil::copy_new` (never over anything, never through a link).
fn copy_aside(vault: &Path, stamp: &str, path: &str, also_taken: impl Fn(&Path) -> bool) -> Result<PathBuf, String> {
    let copy = conflict_name(Path::new(path), stamp, |p| std::fs::symlink_metadata(vault.join(p)).is_ok() || also_taken(p));
    let copy_abs = crate::vault::write_path(vault, &vault.join(&copy)).map_err(|e| e.to_string())?;
    crate::fsutil::copy_new(&vault.join(path), &copy_abs).map_err(|e| format!("could not keep “{path}” before it is replaced: {e}"))?;
    Ok(copy)
}

/// Before `git reset --hard` (SYNC-126): the tracked files whose text differs from `HEAD` right now, because another program
/// or another computer on a shared folder wrote them after the sync committed everything, are copied to conflict copies. The
/// reset would put the commit's text over them. Returns (file, copy) of each; the caller holds the tree lock.
pub fn keep_edited(git: &Git, vault: &Path, stamp: &str) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let listed = git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", "HEAD"])?;
    let mut made: Vec<(PathBuf, PathBuf)> = vec![];
    for path in names(&listed.stdout) {
        if !std::fs::symlink_metadata(vault.join(&path)).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let copy = copy_aside(vault, stamp, &path, |p| made.iter().any(|(_, c)| c == p))?;
        made.push((PathBuf::from(&path), copy));
    }
    Ok(made)
}
