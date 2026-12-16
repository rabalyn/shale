//! A merge of the sync never deletes a file of the other devices that this device never had (SYNC-120, #1378, #1465).
//!
//! Two checks, both on what is about to be committed or pushed, never on what was undone afterwards:
//!
//! - [`check_merge`], **before** the sync's merge is committed (a clean merge, and `resolve` after its `git add`): the index is written as a tree and
//!   [`foreign_deletions`] is asked about it. A file found is an error, and the caller undoes the merge that is still going (`undo_failed_merge`).
//!   Nothing is committed, so a failed or cut-off undo can never leave a bad merge commit at `HEAD` (that was #1465).
//! - [`before_push`], right before every push attempt: a merge of the sync in `<remote tip>..HEAD` (an older Shale undid a bad merge with a commit that
//!   stayed, or the program ended) that deletes files of the others which `HEAD` does not hold is repaired: the files are written again from the merge's second
//!   parent, only where nothing is on the disk, committed with Shale's message, checked once more, and then the push goes on.

use super::cycle::Report;
use crate::git::{commit, history, lfs, rev, Git, Options, TreeLock};
use std::collections::{BTreeMap, BTreeSet};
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

/// The files `theirs` has and `new` (the merge of `ours` and `theirs`: a commit or the tree that is about to become one) lacks although the history of `ours` never had them:
/// the person cannot have deleted what this device never held (SYNC-120, #1378).
pub(super) fn foreign_deletions(git: &Git, vault: &Path, ours: &str, theirs: &str, new: &str) -> Result<Vec<String>, String> {
    let gone = names(&git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", "--diff-filter=D", theirs, new])?.stdout);
    let mut known: BTreeSet<String> = BTreeSet::new();
    for chunk in gone.chunks(CHUNK) {
        let mut a: Vec<OsString> = ["log", "-m", "--format=", "--name-only", "-z", "--no-renames", ours, "--"].iter().map(OsString::from).collect();
        a.extend(chunk.iter().map(|p| OsString::from(format!(":(literal){p}"))));
        let a: Vec<&OsStr> = a.iter().map(OsString::as_os_str).collect();
        known.extend(names(&git.ok(vault, &a)?.stdout));
    }
    Ok(gone.into_iter().filter(|p| !known.contains(p)).collect())
}

/// SYNC-120, before the commit of the merge that is going in the vault (`HEAD` and `MERGE_HEAD` are its sides, the index holds the result): an error that names the count and the first
/// file when the result deletes files of the others that were never here. Nothing is changed.
pub(super) fn check_merge(git: &Git, vault: &Path) -> Result<(), String> {
    let ours = rev(git, vault, "HEAD")?.ok_or("HEAD vanished during the merge")?;
    let theirs = rev(git, vault, "MERGE_HEAD")?.ok_or("MERGE_HEAD vanished during the merge")?;
    let tree = git.ok(vault, args!["write-tree"])?.text();
    let foreign = foreign_deletions(git, vault, &ours, &theirs, &tree)?;
    match foreign.first() {
        None => Ok(()),
        Some(first) => Err(format!("the merge would have deleted {} file(s) of the others that were never here (for example “{first}”); nothing was pushed", foreign.len())),
    }
}

/// A file of the others that a merge of the sync deleted and `HEAD` lacks, and the merge's second parent (the remote's side), where it can be found.
struct Missing {
    path: String,
    second: String,
}

/// The merges of `base..HEAD` as (commit, parents, message), oldest last; none in the usual case (one git call).
fn merges_in(git: &Git, vault: &Path, base: &str) -> Result<Vec<(String, String, String)>, String> {
    let range = format!("{base}..HEAD");
    let out = git.ok(vault, args!["log", "--merges", "--format=%H%x1f%P%x1f%B%x1e", range])?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let mut found = vec![];
    for item in text.split('\u{1e}') {
        let mut it = item.trim_start_matches('\n').splitn(3, '\u{1f}');
        if let (Some(id), Some(parents), Some(body)) = (it.next(), it.next(), it.next()) {
            found.push((id.to_string(), parents.to_string(), body.to_string()));
        }
    }
    Ok(found)
}

/// The files of `HEAD`'s tree.
fn head_files(git: &Git, vault: &Path) -> Result<BTreeSet<String>, String> {
    Ok(names(&git.ok(vault, args!["ls-tree", "-r", "--name-only", "-z", "HEAD"])?.stdout).into_iter().collect())
}

/// The files that a commit of `merge..HEAD` added (a file that came back after the merge and was deleted again by the person is their deletion).
fn added_since(git: &Git, vault: &Path, merge: &str) -> Result<BTreeSet<String>, String> {
    let range = format!("{merge}..HEAD");
    Ok(names(&git.ok(vault, args!["log", "--format=", "--name-only", "-z", "--no-renames", "--diff-filter=A", range])?.stdout).into_iter().collect())
}

/// Every file that a merge of the sync in `base..HEAD` deleted although this device never had it, that `HEAD` lacks, and that no later commit added. A merge is the sync's when it
/// carries the `Shale-Reason: merge` trailer of its message; one the person made in git is theirs and not looked at.
fn left_over(git: &Git, vault: &Path, base: &str) -> Result<Vec<Missing>, String> {
    let mut missing: BTreeMap<String, String> = BTreeMap::new();
    let mut held: Option<BTreeSet<String>> = None;
    for (id, parents, body) in merges_in(git, vault, base)? {
        let sides: Vec<&str> = parents.split_whitespace().collect();
        if sides.len() != 2 || history::parse_message(&body).reason != Some(history::Reason::Merge) {
            continue;
        }
        let gone = foreign_deletions(git, vault, sides[0], sides[1], &id)?;
        if gone.is_empty() {
            continue;
        }
        if held.is_none() {
            held = Some(head_files(git, vault)?);
        }
        let added = added_since(git, vault, &id)?;
        for path in gone {
            if !held.as_ref().is_some_and(|h| h.contains(&path)) && !added.contains(&path) {
                missing.entry(path).or_insert_with(|| sides[1].to_string());
            }
        }
    }
    Ok(missing.into_iter().map(|(path, second)| Missing { path, second }).collect())
}

/// What the person is told when `n` files could not be brought back: no push, which file, and what to do.
fn stuck(n: usize, m: &Missing, why: &str) -> String {
    let short: String = m.second.chars().take(12).collect();
    format!(
        "a merge made earlier (by an older Shale, or by a sync that was cut off) deleted {n} file(s) of your other devices that were never here, and “{}” could not be brought back: {why}. Nothing was pushed. \
         Put the file back yourself: run `git checkout {short} -- \"{}\"` in the vault folder (the files are still in the remote's version, commit {short}) and commit it, or move away what is in its place; the next sync looks again",
        m.path, m.path
    )
}

/// The entries of the tree `commit` as path → (mode, object).
fn tree_entries(git: &Git, vault: &Path, commit: &str) -> Result<BTreeMap<String, (String, String)>, String> {
    let listed = git.ok(vault, args!["ls-tree", "-r", "-z", commit])?;
    let mut entries = BTreeMap::new();
    for entry in listed.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let entry = String::from_utf8_lossy(entry);
        let (meta, path) = entry.split_once('\t').ok_or("unexpected git ls-tree output")?;
        let mut it = meta.split(' ');
        let (mode, _kind, oid) = (it.next().unwrap_or(""), it.next(), it.next().unwrap_or(""));
        entries.insert(path.to_string(), (mode.to_string(), oid.to_string()));
    }
    Ok(entries)
}

/// Write the file `path` as it is in `entry`, only where nothing is on the disk (never over a file, a link or a folder). A pointer of LFS is written as the file when this
/// repository holds it, as `resolve` does (SYNC-022); the mode is the one a new file gets.
fn write_back(git: &Git, vault: &Path, path: &str, entry: Option<&(String, String)>) -> Result<(), String> {
    let Some((mode, oid)) = entry else { return Err("the remote's version has no such file".into()) };
    if !mode.starts_with("100") {
        return Err("it is a link or a submodule".into());
    }
    let bytes = lfs::expand(git, vault, git.ok(vault, args!["cat-file", "blob", oid])?.stdout);
    let abs = crate::vault::write_path(vault, &vault.join(path)).map_err(|e| e.to_string())?;
    if let Some(parent) = abs.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("could not make {}: {e}", parent.display()))?;
    }
    crate::fsutil::create_new(&abs, &bytes).map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { "something is in its place".to_string() } else { e.to_string() })
}

/// Write every missing file back, stage them with literal paths and commit them once with Shale's message. A file that cannot be written ends the sync with an error that says
/// what to do; the files written until then stay on the disk and the next sync commits them as ordinary new files.
fn bring_back(git: &Git, vault: &Path, opts: &Options, ident: &[String], missing: &[Missing], report: &mut Report) -> Result<(), String> {
    let mut written: Vec<&str> = vec![];
    let mut entries: BTreeMap<&str, BTreeMap<String, (String, String)>> = BTreeMap::new();
    for m in missing {
        if let std::collections::btree_map::Entry::Vacant(slot) = entries.entry(m.second.as_str()) {
            slot.insert(tree_entries(git, vault, &m.second)?);
        }
        let of_second = entries.get(m.second.as_str()).and_then(|e| e.get(&m.path));
        write_back(git, vault, &m.path, of_second).map_err(|why| stuck(missing.len(), m, &why))?;
        written.push(&m.path);
    }
    for chunk in written.chunks(CHUNK) {
        let mut a: Vec<OsString> = ["add", "--force", "--"].iter().map(OsString::from).collect();
        a.extend(chunk.iter().map(|p| OsString::from(format!(":(literal){p}"))));
        let a: Vec<&OsStr> = a.iter().map(OsString::as_os_str).collect();
        git.ok(vault, &a)?;
    }
    let msg = opts.message(&format!("Sync from {}: {} file(s) of other devices brought back", opts.host, written.len()), history::Reason::Sync);
    commit(git, vault, ident, &["commit", "--quiet", "-m", &msg])?;
    for p in written {
        report.brought_back.push(p.to_string());
        if !report.changed.contains(&PathBuf::from(p)) {
            report.changed.push(PathBuf::from(p));
        }
    }
    Ok(())
}

/// SYNC-120, right before a push attempt (and before the push of LFS files): `base` is the remote's tip, None before the first push (nothing of the others is on the remote then, and
/// nothing is checked). A merge of the sync in `base..HEAD` that deleted files of the others which `HEAD` lacks is repaired (see the module): the files come back from the merge's
/// second parent under the tree lock, and the check runs once more. An error means: no push.
pub(super) fn before_push(git: &Git, vault: &Path, opts: &Options, ident: &[String], tree: &TreeLock, base: Option<&str>, report: &mut Report) -> Result<(), String> {
    let Some(base) = base else { return Ok(()) };
    let missing = left_over(git, vault, base)?;
    if missing.is_empty() {
        return Ok(());
    }
    let _tree = tree.hold();
    bring_back(git, vault, opts, ident, &missing, report)?;
    match left_over(git, vault, base)?.first() {
        Some(m) => Err(stuck(missing.len(), m, "it is still missing after it was written")),
        None => Ok(()),
    }
}
