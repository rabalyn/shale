//! A merge of the sync never deletes a file of the other devices that this device never had (SYNC-120, #1378, #1465).
//!
//! Two checks, both on what is about to be committed or pushed, never on what was undone afterwards:
//!
//! - [`check_merge`], **before** the sync's merge is committed (a clean merge, and `resolve` after its `git add`): the index is written as a tree and
//!   [`foreign_deletions`] is asked about it. A file found is an error, and the caller undoes the merge that is still going (`undo_failed_merge`).
//!   Nothing is committed, so a failed or cut-off undo can never leave a bad merge commit at `HEAD` (that was #1465).
//! - [`before_push`], right before every push attempt: a merge of the sync in `<remote tip>..HEAD` (an older Shale undid a bad merge with a commit that
//!   stayed, or the program ended) that deletes files of the others which `HEAD` does not hold is repaired, but only for what the push would really delete, a file that
//!   the remote's tip holds: the files are written again as the remote's tip has them, only where nothing is on the disk, committed with Shale's message, checked once
//!   more, and then the push goes on. A file that cannot be written does not keep the others away.

use super::cycle::Report;
use crate::git::{commit, history, lfs, names, rev, Git, Options, TreeLock};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(AsRef::<OsStr>::as_ref(&$a)),*] };
}

/// How many paths one git call gets.
const CHUNK: usize = 100;

/// The files `theirs` has and `new` (the merge of `ours` and `theirs`: a commit or the tree that is about to become one) lacks although the history of `ours` never had them:
/// the person cannot have deleted what this device never held (SYNC-120, #1378).
pub(super) fn foreign_deletions(git: &Git, vault: &Path, ours: &str, theirs: &str, new: &str) -> Result<Vec<PathBuf>, String> {
    // (names are bytes, #1475: a name that is not UTF-8 is found under exactly its bytes, so a person's deletion of it is theirs)
    let gone = names::paths(&git.ok(vault, args!["diff", "--name-only", "-z", "--no-renames", "--diff-filter=D", theirs, new])?.stdout)?;
    let mut known: BTreeSet<PathBuf> = BTreeSet::new();
    for chunk in gone.chunks(CHUNK) {
        let mut a: Vec<OsString> = ["log", "-m", "--format=", "--name-only", "-z", "--no-renames", ours, "--"].iter().map(OsString::from).collect();
        a.extend(chunk.iter().map(|p| names::literal(p)));
        let a: Vec<&OsStr> = a.iter().map(OsString::as_os_str).collect();
        known.extend(names::paths(&git.ok(vault, &a)?.stdout)?);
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
        Some(first) => Err(format!("the merge would have deleted {} file(s) of the others that were never here (for example “{}”); nothing was pushed", foreign.len(), names::show(first))),
    }
}

/// A file of the others that a merge of the sync deleted, as the remote's tip holds it (mode and object).
struct Missing {
    path: PathBuf,
    mode: String,
    oid: String,
}

/// Why a file could not be brought back, in words that never advise an overwrite.
struct Cant {
    why: String,
    /// `git checkout` may be advised: the reason is none of an occupied place or an unsafe name. Checked again when the text is made: `bring_back` looks at the disk again (nothing
    /// stands at the path now) and `short_advice` checks that the name may be shown in a command (`shell_safe_name`).
    command: bool,
}

impl Cant {
    fn occupied(path: &Path, at: &Path) -> Cant {
        let same = at == path;
        let (path, shown_at) = (names::show(path), names::show(at));
        let place = if same { format!("something of yours is at “{path}”") } else { format!("something of yours is at “{shown_at}”, where the folder of “{path}” belongs") };
        Cant { why: format!("{place}; rename it or move it away, then sync again, and the sync brings the file of the other device back itself"), command: false }
    }

    fn other(why: impl Into<String>, command: bool) -> Cant {
        Cant { why: why.into(), command }
    }
}

/// The merges of `base..HEAD` as (commit, parents, message); none in the usual case (one git call).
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
fn head_files(git: &Git, vault: &Path) -> Result<BTreeSet<PathBuf>, String> {
    Ok(names::paths(&git.ok(vault, args!["ls-tree", "-r", "--name-only", "-z", "HEAD"])?.stdout)?.into_iter().collect())
}

/// The files that a commit of `merge..HEAD` added (a file that came back after the merge and was deleted again by the person is their deletion).
fn added_since(git: &Git, vault: &Path, merge: &str) -> Result<BTreeSet<PathBuf>, String> {
    let range = format!("{merge}..HEAD");
    Ok(names::paths(&git.ok(vault, args!["log", "--format=", "--name-only", "-z", "--no-renames", "--diff-filter=A", range])?.stdout)?.into_iter().collect())
}

/// The entries of the tree `commit` as path → (mode, object).
fn tree_entries(git: &Git, vault: &Path, commit: &str) -> Result<BTreeMap<PathBuf, (String, String)>, String> {
    let listed = git.ok(vault, args!["ls-tree", "-r", "-z", commit])?;
    let mut entries = BTreeMap::new();
    for entry in listed.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let (meta, path) = names::ls_entry(entry)?;
        let mut it = meta.split(' ');
        let (mode, _kind, oid) = (it.next().unwrap_or(""), it.next(), it.next().unwrap_or(""));
        entries.insert(path, (mode.to_string(), oid.to_string()));
    }
    Ok(entries)
}

/// Every file that a merge of the sync in `base..HEAD` deleted although this device never had it, that `HEAD` lacks, that no later commit added **and that the remote's tip
/// `base` holds**: only that is what a push would delete (a file that another device deleted on purpose since, or a purge took out, is not in `base` and is never brought
/// back). A merge is the sync's when it carries the `Shale-Reason: merge` trailer of its message; one the person made in git is theirs and not looked at. No tree is read when no
/// merge has a foreign deletion.
fn left_over(git: &Git, vault: &Path, base: &str) -> Result<Vec<Missing>, String> {
    let mut gone: BTreeSet<PathBuf> = BTreeSet::new();
    let mut held: Option<BTreeSet<PathBuf>> = None;
    for (id, parents, body) in merges_in(git, vault, base)? {
        let sides: Vec<&str> = parents.split_whitespace().collect();
        if sides.len() != 2 || history::parse_message(&body).reason != Some(history::Reason::Merge) {
            continue;
        }
        let deleted = foreign_deletions(git, vault, sides[0], sides[1], &id)?;
        if deleted.is_empty() {
            continue;
        }
        if held.is_none() {
            held = Some(head_files(git, vault)?);
        }
        let added = added_since(git, vault, &id)?;
        gone.extend(deleted.into_iter().filter(|p| !held.as_ref().is_some_and(|h| h.contains(p)) && !added.contains(p)));
    }
    if gone.is_empty() {
        return Ok(vec![]);
    }
    let at_base = tree_entries(git, vault, base)?;
    let mut missing = vec![];
    for path in gone {
        if let Some((mode, oid)) = at_base.get(&path) {
            missing.push(Missing { mode: mode.clone(), oid: oid.clone(), path });
        }
    }
    Ok(missing)
}

/// May Shale write this name that came from the remote? It is the one place that writes such names without git's own path check, so a part that is empty, `.` or `..`, one that
/// git or Windows reads as git's folder (`.git`, `git~1`, with trailing dots or blanks, any case) is refused. A backslash or a colon is refused **only on Windows** (a separator,
/// a drive or a stream there); on Linux and macOS they are ordinary characters of a name ("Meeting 10:30.md"), and refusing them would block the push for good.
pub(super) fn safe_name(path: &Path) -> bool {
    // (the bytes are compared, #1475: a name that is not UTF-8 may be written back on Linux when its parts pass the same checks)
    let bytes = names::raw_bytes(path);
    !bytes.is_empty()
        && !(cfg!(windows) && bytes.iter().any(|b| matches!(b, b'\\' | b':')))
        && bytes.split(|b| *b == b'/').all(|part| {
            let end = part.iter().rposition(|b| !matches!(b, b'.' | b' ')).map_or(0, |i| i + 1);
            let bare = part[..end].to_ascii_lowercase();
            !part.is_empty() && part != b".".as_slice() && part != b"..".as_slice() && !bare.is_empty() && bare != b".git".as_slice() && bare != b"git~1".as_slice()
        })
}

/// What stands at `path` or at one of its folders: the first place that is no folder (a file, a link) or, for the file itself, anything. None: nothing in the way (a missing folder
/// ends the look: nothing below it can exist).
fn in_the_way(vault: &Path, path: &Path) -> Result<Option<PathBuf>, Cant> {
    let mut at = PathBuf::new();
    let total = path.components().count();
    for (i, part) in path.components().enumerate() {
        at.push(part);
        match std::fs::symlink_metadata(vault.join(&at)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(Cant::other(format!("could not look at “{}”: {e}", names::show(&at)), false)),
            Ok(m) if i + 1 < total && m.is_dir() => {}
            Ok(_) => return Ok(Some(at)),
        }
    }
    Ok(None)
}

/// Write the file `m` as the remote's tip has it, only where nothing is on the disk (never over a file, a link or a folder). A plain file that holds exactly these bytes is
/// already there, which counts as written (an ignored path, which `git add -A` does not take, would else stay in the way for ever). A pointer of LFS is written as the file
/// when this repository holds it, as `resolve` does (SYNC-022); the mode is the one a new file gets.
fn write_back(git: &Git, vault: &Path, m: &Missing) -> Result<(), Cant> {
    if !safe_name(&m.path) {
        return Err(Cant::other("its name is not one that is safe to write, so it was left alone", false));
    }
    if !m.mode.starts_with("100") {
        return Err(Cant::other("it is a link or a submodule", true));
    }
    let bytes = git.ok(vault, args!["cat-file", "blob", m.oid]).map_err(|e| Cant::other(format!("its object could not be read: {e}"), true))?.stdout;
    let bytes = lfs::expand(git, vault, bytes);
    if let Some(at) = in_the_way(vault, &m.path)? {
        let same = at == m.path && std::fs::symlink_metadata(vault.join(&at)).is_ok_and(|md| md.is_file()) && crate::fsutil::read(vault.join(&at)).is_ok_and(|now| now == bytes);
        return if same { Ok(()) } else { Err(Cant::occupied(&m.path, &at)) };
    }
    let abs = crate::vault::write_path(vault, &vault.join(&m.path)).map_err(|e| Cant::other(e.to_string(), false))?;
    if let Some(parent) = abs.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Cant::other(format!("could not make {}: {e}", parent.display()), true))?;
    }
    match crate::fsutil::create_new(&abs, &bytes) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(Cant::occupied(&m.path, &m.path)),
        Err(e) => Err(Cant::other(e.to_string(), true)),
    }
}

/// The error when `left` of `n` files could not be brought back: `first` is the first of them. It says what happened and what to do; `git checkout` (which overwrites what
/// stands at the path) is advised only when nothing stands there now.
fn stuck(n: usize, left: usize, first: &Missing, cant: &Cant, base: &str) -> String {
    let short: String = base.chars().take(12).collect();
    format!(
        "a merge made earlier (by an older Shale, or by a sync that was cut off) deleted {n} file(s) of your other devices that were never here; {} of them were brought back and {left} could not be, the first is “{}”: {}. Nothing was pushed; the next sync looks again{}",
        n - left,
        names::show(&first.path),
        cant.why,
        short_advice(cant, &short, &first.path)
    )
}

/// May this name from the remote be shown inside a command that the person copies into a terminal? Only letters, digits, blanks (the plain space only) and `/ . _ -`, and no
/// leading `-`. A crafted name with a quote, `$(`, a backtick, a line break or a `;` would else run as a shell command in their terminal (the name comes from the remote).
pub(super) fn shell_safe_name(path: &str) -> bool {
    !path.is_empty() && !path.starts_with('-') && path.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '/' | '.' | '_' | '-'))
}

fn short_advice(cant: &Cant, short: &str, path: &Path) -> String {
    if !cant.command {
        String::new()
    // (a name that is not UTF-8 is never shown in a command)
    } else if let Some(text) = path.to_str().filter(|t| shell_safe_name(t)) {
        format!(". To do it yourself, run `git checkout {short} -- \"{text}\"` in the vault folder and commit it")
    } else {
        ". Bring it back with git, or ask whoever added it to rename it".to_string()
    }
}

/// Write every missing file back, stage those that are there with literal paths and commit them once with Shale's message; a file that cannot be written does not keep the others
/// away. The first that could not be is the error (with how many are left), after the others are committed and named in the report. A crash after the writes leaves files that
/// the next sync's `add -A` commits, except an ignored path: there the file in the place with exactly these bytes counts as written and is staged then (`write_back`).
fn bring_back(git: &Git, vault: &Path, opts: &Options, ident: &[String], missing: &[Missing], base: &str, report: &mut Report) -> Result<(), String> {
    let mut ready: Vec<&Path> = vec![];
    let mut failed: Vec<(&Missing, Cant)> = vec![];
    for m in missing {
        match write_back(git, vault, m) {
            Ok(()) => ready.push(&m.path),
            Err(mut cant) => {
                // (a look right now: where something stands, no command that would overwrite it)
                cant.command = cant.command && std::fs::symlink_metadata(vault.join(&m.path)).is_err();
                failed.push((m, cant));
            }
        }
    }
    if !ready.is_empty() {
        for chunk in ready.chunks(CHUNK) {
            let mut a: Vec<OsString> = ["add", "--force", "--"].iter().map(OsString::from).collect();
            a.extend(chunk.iter().map(|p| names::literal(p)));
            let a: Vec<&OsStr> = a.iter().map(OsString::as_os_str).collect();
            git.ok(vault, &a)?;
        }
        let msg = opts.message(&format!("Sync from {}: {} file(s) of other devices brought back", opts.host, ready.len()), history::Reason::Sync);
        commit(git, vault, ident, &["commit", "--quiet", "-m", &msg])?;
        for p in ready {
            report.brought_back.push(names::show(p));
            if !report.changed.iter().any(|c| c == p) {
                report.changed.push(p.to_path_buf());
            }
        }
    }
    match failed.first() {
        Some((first, cant)) => Err(stuck(missing.len(), failed.len(), first, cant, base)),
        None => Ok(()),
    }
}

/// SYNC-120, right before a push attempt (and before the push of LFS files): `base` is the remote's tip, None before the first push (nothing of the others is on the remote then, and
/// nothing is checked). A merge of the sync in `base..HEAD` that deleted files of the others which `HEAD` lacks and `base` holds is repaired (see the module): the files come back
/// as `base` has them under the tree lock, and the check runs once more. An error means: no push. A `base` that is no ancestor of `HEAD` is a push that git refuses anyway.
pub(super) fn before_push(git: &Git, vault: &Path, opts: &Options, ident: &[String], tree: &TreeLock, base: Option<&str>, report: &mut Report) -> Result<(), String> {
    let Some(base) = base else { return Ok(()) };
    if !git.run(vault, args!["merge-base", "--is-ancestor", base, "HEAD"])?.ok {
        return Ok(());
    }
    let missing = left_over(git, vault, base)?;
    if missing.is_empty() {
        return Ok(());
    }
    let _tree = tree.hold();
    bring_back(git, vault, opts, ident, &missing, base, report)?;
    match left_over(git, vault, base)?.first() {
        Some(m) => Err(stuck(missing.len(), 1, m, &Cant::other("it is still missing after it was written", false), base)),
        None => Ok(()),
    }
}
