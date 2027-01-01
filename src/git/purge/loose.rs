//! What is left of a deleted message in the vault's own `.git` outside of every history (CHAT-590): a deletion is finished only when it is gone or named.
//!
//! `git add` writes the text of a file into the repository before the personal-data check looks at it. A chat note is taken out of the index again and its version goes to the store
//! of held-back files (SYNC-245), and what `git add` wrote stays behind without a name.
//!
//! [`sweep`] judges every blob that the histories do not hold by the rules of the search of the history ([`search::judge_loose`]). It removes a blob **only** when git itself says that
//! nothing in the repository names it ([`unnamed`]): no ref, no reflog, no stash, no index and no `HEAD` of any worktree, and **no other object**, so also no commit or tree that is
//! lost, fetched, shelved by a rebase or part of a merge that is going on. That look is made under the tree lock, right before the removal; when it cannot be made, nothing is removed.
//! What stays is given back, and the run says it.

use super::control::{self, Point};
use super::objects::{self, is_oid};
use super::recovery::{kept_remains, lock};
use super::report::{merge_remains, Remain};
use super::search::{self, Mode};
use super::{addons_of, commit_refs, complete_held, exec_ok, list_commits, os, targets, tips, unknown_of, MediaFolder, Redaction, Repo, Targets};
use crate::git::{TreeGuard, TreeLock};
use std::collections::{BTreeMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Remove what is left of the deletions `reds` in the vault's own repository `repo` outside of every history. `held` is the store of held-back files, before it is cleaned: it knows the
/// notes of the deletions and the blobs of their files. Returns what is still there, and what cannot be said for sure to be the deleted message.
pub(super) fn sweep(repo: &Repo, held: Option<&Repo>, tree: &TreeLock, reds: &[Redaction]) -> Result<Vec<Remain>, String> {
    let blobs = outside(repo)?;
    if blobs.is_empty() {
        return Ok(vec![]);
    }
    super::check_cancel()?;
    // the whole list of the person's blocks that go (CHAT-447), from both histories
    let (mut reds, mut now) = complete_held(repo, reds)?;
    if let Some(held) = held {
        (reds, now) = complete_held(held, &reds)?;
    }
    let mut t = targets(&reds, &MediaFolder::load(&repo.vault), &addons_of(&repo.vault));
    t.unknown = unknown_of(&reds, &now);
    let mut scope = search::scope(repo, &t, Mode::Own)?;
    let mut files = BTreeMap::new();
    if let Some(held) = held {
        scope.join(search::scope(held, &t, Mode::Own)?);
        files = files_in(held, &t)?;
    }
    let (of_files, rest): (Vec<String>, Vec<String>) = blobs.into_iter().partition(|id| files.contains_key(id));
    // (id, name of the note or file) of the blobs that hold something of the deletions
    let mut found: Vec<(String, String)> = of_files.into_iter().map(|id| (id.clone(), files[&id].clone())).collect();
    let mut remains: Vec<Remain> = vec![];
    for (id, note, why) in search::judge_loose(repo, &t, &scope, &rest)? {
        match why {
            None => found.push((id, note)),
            Some(reason) => match remains.iter_mut().find(|r| r.note == note && r.reason == reason) {
                Some(r) => r.versions += 1,
                None => remains.push(Remain { note, versions: 1, reason }),
            },
        }
    }
    if !found.is_empty() {
        remove_unnamed(repo, &lock(tree)?, &found)?;
        // the repository is asked again: only what is really gone is not said
        let now: HashSet<String> = outside(repo)?.into_iter().collect();
        found.retain(|(id, _)| now.contains(id));
        merge_remains(&mut remains, &kept_remains(&found));
    }
    Ok(remains)
}

/// The blobs of the repository that no commit of a branch, a tag or a remote-tracking branch holds: the search of the history does not see them. A part of the history that is not on
/// this computer hides nothing: more blobs are looked at then, not fewer.
fn outside(repo: &Repo) -> Result<Vec<String>, String> {
    let out = exec_ok(repo, &["cat-file", "--batch-all-objects", "--unordered", "--batch-check=%(objecttype) %(objectname)"], &[], None)?;
    let blobs: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.strip_prefix("blob ")).filter(|id| is_oid(id)).map(String::from).collect();
    let tips = tips(&commit_refs(repo)?);
    if blobs.is_empty() || tips.is_empty() {
        return Ok(blobs);
    }
    let asked = format!("{}\n", tips.join("\n")).into_bytes();
    let held = exec_ok(repo, &["rev-list", "--objects", "--missing=allow-any", "--stdin"], &[], Some(asked))?;
    let held: HashSet<String> = String::from_utf8_lossy(&held.stdout).lines().filter_map(|l| l.split(' ').next()).map(String::from).collect();
    Ok(blobs.into_iter().filter(|id| !held.contains(id)).collect())
}

/// The blobs that the commits of `held` have at the paths of the files of the deletions, each with the name of its file: a picture holds no block id, so it is known by its content.
fn files_in(held: &Repo, t: &Targets) -> Result<BTreeMap<String, String>, String> {
    let tips = tips(&commit_refs(held)?);
    if t.files.is_empty() || tips.is_empty() {
        return Ok(BTreeMap::new());
    }
    let paths: Vec<Vec<u8>> = t.files.iter().cloned().collect();
    let commits: Vec<String> = list_commits(held, &tips)?.into_iter().map(|(sha, _)| sha).collect();
    let found = objects::walk(held, &commits, &paths)?;
    Ok(found.into_iter().flatten().map(|f| (f.oid, String::from_utf8_lossy(&paths[f.path]).into_owned())).collect())
}

/// Remove the files of those of `found` that nothing in the repository names. A git program of the person does not take the tree lock, so one that is at work stops this before and
/// after the look, and a file that was written again meanwhile (`git add` of the same text gives the file that is there a new time) stays.
fn remove_unnamed(repo: &Repo, tree: &TreeGuard, found: &[(String, String)]) -> Result<(), String> {
    // (the repository's own objects: what another repository lends is in a folder of that one)
    let dir = git_path(repo, "objects")?;
    let worktrees = git_path(repo, "worktrees")?;
    let files: Vec<(&String, PathBuf, SystemTime)> = found
        .iter()
        .filter_map(|(id, _)| {
            let folder = dir.join(&id[..2]);
            // (a link would lead to the objects of another repository)
            if dir.is_symlink() || folder.is_symlink() {
                return None;
            }
            let file = folder.join(&id[2..]);
            let at = written(&file)?;
            Some((id, file, at))
        })
        .collect();
    if files.is_empty() {
        return Ok(());
    }
    // after the times were read: a program that wrote a file again before that has ended, and git sees its index, or its lock is still there
    not_at_work(&worktrees)?;
    control::at(Point::Timed)?;
    let Some(free) = unnamed(repo)? else { return Ok(()) };
    control::at(Point::Unnamed)?;
    not_at_work(&worktrees)?;
    for (_, file, _) in files.iter().filter(|(id, file, at)| free.contains(*id) && written(file) == Some(*at)) {
        remove(tree, file)?;
    }
    Ok(())
}

/// The blobs that nothing in the repository names, as git says it: it starts at the refs, the reflogs, and the index and `HEAD` of every worktree, and leaves out what any other
/// object names, whether that one is reached or not. None: git found a part of the repository that is missing or cannot be read, or it is too old to be asked, so it is not known.
fn unnamed(repo: &Repo) -> Result<Option<HashSet<String>>, String> {
    if !sees_all(repo.git.version().as_deref()) {
        return Ok(None);
    }
    let out = repo.run(&os(&["fsck", "--connectivity-only", "--dangling", "--no-progress"]))?;
    Ok(out.ok.then(|| String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.strip_prefix("dangling blob ")).map(String::from).collect()))
}

/// Whether the git of this version looks at the index of every worktree. An older one knew only its own, and a local vault may be used with one: it is asked from the version on that the
/// connections need too.
fn sees_all(version: Option<&str>) -> bool {
    version.is_some_and(|v| crate::sandbox::policies::git::check_version_text(v).is_ok())
}

/// An error while a git program works on the index of the repository or of one of its worktrees: what it added is not in the index yet.
fn not_at_work(worktrees: &Path) -> Result<(), String> {
    let mut locks = vec![worktrees.with_file_name("index.lock")];
    match std::fs::read_dir(worktrees) {
        Ok(dir) => {
            for entry in dir {
                locks.push(entry.map_err(|e| format!("the worktrees of the repository could not be listed: {e}"))?.path().join("index.lock"));
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(format!("the worktrees of the repository could not be listed: {e}")),
    }
    if locks.iter().any(|l| l.try_exists().unwrap_or(true)) {
        return Err("another git program is at work in the vault's repository, or left its index.lock there".into());
    }
    Ok(())
}

fn git_path(repo: &Repo, name: &str) -> Result<PathBuf, String> {
    Ok(repo.vault.join(repo.ok(&os(&["rev-parse", "--git-path", name]))?.text()))
}

fn written(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).and_then(|m| m.modified()).ok()
}

/// Remove the file of an object; none is fine (git packed it meanwhile, and the caller looks again).
fn remove(_tree: &TreeGuard, file: &Path) -> Result<(), String> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(format!("an old version in the repository could not be removed: {e}")),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-590
    #[test]
    fn chat_590_an_old_git_is_not_asked_what_nothing_names() {
        // the break: in `sees_all` say yes for every version
        assert!(sees_all(Some("git version 2.47.0")) && sees_all(Some("git version 2.98.1")));
        for old in [Some("git version 2.39.5"), Some("git version 2.46.9"), Some("no version"), None] {
            assert!(!sees_all(old), "{old:?}");
        }
    }
}
