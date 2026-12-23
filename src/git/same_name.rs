//! Two names that the disk of the vault takes as one (#1415, SYNC-142, SYNC-143).
//!
//! `Note.md` and `note.md`, or one name in two Unicode forms (`é` as one letter or as `e` and an accent), are two files on Linux and one file on a disk that ignores case
//! (Windows, macOS) or normalises names. A repository can hold both names, because git keeps names as bytes; the disk of such a device can hold one file for the two. What
//! git then does is quiet and wrong: the file holds one text, the other name looks "modified" and the next `git add -A` commits the wrong text under it, or looks "deleted"
//! and the sync would push a deletion that nobody made.
//!
//! - **SYNC-142**: git is told what the disk does (`-c core.ignorecase=…` on every call, [`core_ignorecase`]), so its own index and its renames only in case follow the disk.
//! - **SYNC-143**: the names of a commit that one disk takes as one are found ([`find_pairs`]: a pure key first, then the disk itself, [`disk_takes_as_one`]). The sync stops,
//!   with words for the person, before a merge, a fast-forward, a rebase or a reset would take a second name in ([`refuse_result`]); the names of a pair that `HEAD` has
//!   already are left out of every commit ([`head_pairs`], [`unstage`]); and a pair that the other device has renamed away is taken in by a merge that keeps the one file's
//!   text first ([`release`], [`write_missing`]).

use super::incoming::{self, Kept};
use super::{conflict_name, lfs, names, rev, Git};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(AsRef::<OsStr>::as_ref(&$a)),*] };
}

/// A git call in `dir` is told what the disk of the vault does with names (SYNC-142): `["-c", "core.ignorecase=true"]` when `dir/.git` can be found as `dir/.GIT` (the disk
/// ignores case), `…=false` when it cannot (it tells names apart), nothing when the disk gave no clear answer. The repository's own configuration is never written: a repository that
/// was copied from another computer says what that disk did, not this one. Only in a folder that is a repository.
pub(crate) fn core_ignorecase(dir: &Path) -> Vec<OsString> {
    if !super::is_repo(dir) {
        return vec![];
    }
    let lookup = std::fs::symlink_metadata(dir.join(".GIT")).map(|_| ()).map_err(|e| e.kind());
    ignore_case_setting(lookup).into_iter().flat_map(|setting| [OsString::from("-c"), OsString::from(setting)]).collect()
}

/// The setting for the answer of the disk to the look-up of `.GIT` (the folder is `.git`): found, the disk ignores case; not found, it does not; any other error, no answer.
pub(crate) fn ignore_case_setting(lookup: Result<(), std::io::ErrorKind>) -> Option<&'static str> {
    match lookup {
        Ok(()) => Some("core.ignorecase=true"),
        Err(std::io::ErrorKind::NotFound) => Some("core.ignorecase=false"),
        Err(_) => None,
    }
}

/// Two names of a list that one disk takes as one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pair {
    pub first: PathBuf,
    pub second: PathBuf,
}

/// What the disk says about two names of one folder: `(folder, one name, the other)`, true when it takes them as one name.
pub type Same<'a> = &'a dyn Fn(&Path, &OsStr, &OsStr) -> bool;

/// The names of a path, without anything else.
fn parts(path: &Path) -> Vec<&OsStr> {
    path.components().filter_map(|c| if let Component::Normal(s) = c { Some(s) } else { None }).collect()
}

/// The key of one name: letter case and Unicode form folded (`vault::name_key`); a name that is not UTF-8 keeps its bytes, so it is never folded into another one.
fn component_key(name: &OsStr) -> Vec<u8> {
    match name.to_str() {
        Some(text) => crate::vault::name_key(text).into_bytes(),
        None => name.as_encoded_bytes().to_vec(),
    }
}

/// The key of a whole path: the keys of its names with `/` between.
fn path_key(path: &Path) -> Vec<u8> {
    let mut key = vec![];
    for (i, part) in parts(path).iter().enumerate() {
        if i > 0 {
            key.push(b'/');
        }
        key.extend(component_key(part));
    }
    key
}

/// SYNC-143, pure: the pairs of `paths` that one disk takes as one. Candidates come from the keys (two paths with the same key, or a file and a path below a folder of the same
/// key: `Note` and `note/x.md`; `A/x.md` and `a/y.md` are two files in one folder and no pair), a map by key, so the work grows with the number of names and the disk is asked
/// only about candidates. Each candidate is confirmed by `same`, name by name: every name that differs must be taken as one (what was answered for a folder and two names is not
/// asked again). Of one key group (sorted first, so the order of `paths` decides nothing) each name is compared with the first name of every class found so far until one confirms
/// it, because a disk may take some of the names of a key as one and not others (case told apart, the Unicode form not): on a disk that takes them all as one this is one question
/// per name.
pub fn find_pairs(paths: &[PathBuf], same: Same) -> Vec<Pair> {
    let mut by_key: HashMap<Vec<u8>, Vec<&PathBuf>> = HashMap::new();
    for p in paths {
        by_key.entry(path_key(p)).or_default().push(p);
    }
    let mut memo: HashMap<(PathBuf, OsString, OsString), bool> = HashMap::new();
    let mut found: Vec<(&PathBuf, &PathBuf)> = vec![];
    for group in by_key.values().filter(|g| g.len() > 1) {
        let mut group = group.clone();
        group.sort();
        let mut classes: Vec<&PathBuf> = vec![];
        for other in group {
            let hit: Option<&PathBuf> = classes.iter().find(|first| **first != other && confirmed(first, other, same, &mut memo)).copied();
            match hit {
                Some(first) => found.push((first, other)),
                None => classes.push(other),
            }
        }
    }
    let mut candidates: Vec<(&PathBuf, &PathBuf)> = vec![];
    // a file against a folder of the same key: every path below the folder is one of the names
    for p in paths {
        let segments = parts(p);
        let mut key: Vec<u8> = vec![];
        for (i, part) in segments.iter().enumerate().take(segments.len().saturating_sub(1)) {
            if i > 0 {
                key.push(b'/');
            }
            key.extend(component_key(part));
            if let Some(files) = by_key.get(&key) {
                candidates.extend(files.iter().map(|f| (*f, p)));
            }
        }
    }
    found.extend(candidates.into_iter().filter(|(a, b)| a != b && confirmed(a, b, same, &mut memo)));
    found.sort();
    found.dedup();
    found.into_iter().map(|(a, b)| Pair { first: a.clone(), second: b.clone() }).collect()
}

/// Does the disk take every name of `a` that differs from the name of `b` at the same place as one name? (A file and a folder: as far as the shorter path goes.)
fn confirmed(a: &Path, b: &Path, same: Same, memo: &mut HashMap<(PathBuf, OsString, OsString), bool>) -> bool {
    let mut at = PathBuf::new();
    for (x, y) in parts(a).into_iter().zip(parts(b)) {
        if x != y {
            let answer = *memo.entry((at.clone(), x.to_os_string(), y.to_os_string())).or_insert_with(|| same(&at, x, y));
            if !answer {
                return false;
            }
        }
        at.push(x);
    }
    true
}

/// Every name that is part of a pair, sorted, each once.
pub fn members(pairs: &[Pair]) -> Vec<PathBuf> {
    let all: BTreeSet<&PathBuf> = pairs.iter().flat_map(|p| [&p.first, &p.second]).collect();
    all.into_iter().cloned().collect()
}

/// The disk's own answer (SYNC-143): in the nearest existing folder above the two names a temporary folder with a hidden name (`.shale-tmp-…`, so nothing commits, indexes or backs
/// it up) gets an empty file with the name `a`, and the name `b` is looked up there. The file and the folder are removed in every case. An error of any kind is the answer "the
/// same": the sync stops, which is the safe side. Only asked about candidates, so a vault without such names pays nothing.
pub(crate) fn disk_takes_as_one(vault: &Path, dir: &Path, a: &OsStr, b: &OsStr) -> bool {
    #[cfg(all(test, target_os = "linux"))]
    if let Some(answer) = tests_disk::answer(dir, a, b) {
        return answer;
    }
    probe(vault, dir, a, b).unwrap_or(true)
}

/// [`disk_takes_as_one`] without the test hook.
pub(super) fn probe(vault: &Path, dir: &Path, a: &OsStr, b: &OsStr) -> std::io::Result<bool> {
    let folder = make_probe_folder(vault, &nearest_folder(vault, dir))?;
    let answer: std::io::Result<bool> = (|| {
        crate::fsutil::create_new_scratch(&folder.join(a), b"")?;
        match std::fs::symlink_metadata(folder.join(b)) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    })();
    // (removed in every case, also after an error: the folder holds nothing but the one empty file)
    let _ = std::fs::remove_dir_all(&folder);
    answer
}

/// The folder `dir` (vault-relative), or the nearest one above it that exists.
fn nearest_folder(vault: &Path, dir: &Path) -> PathBuf {
    let mut at = vault.join(dir);
    while at != vault && !std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_dir()) {
        at.pop();
    }
    at
}

/// A new folder with a hidden name below `base` (never one that is there: a name that exists is skipped).
pub(super) fn make_probe_folder(vault: &Path, base: &Path) -> std::io::Result<PathBuf> {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    crate::vault::write_path(vault, base)?;
    loop {
        let folder = base.join(format!("{}same-{:x}", shale_fsio::TMP_PREFIX, NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        match crate::fsutil::create_private_dir_new(&folder) {
            Ok(()) => return Ok(folder),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

/// The pairs among `names` for the disk of `vault`.
fn pairs_among(vault: &Path, all: &[PathBuf]) -> Vec<Pair> {
    find_pairs(all, &|dir, a, b| disk_takes_as_one(vault, dir, a, b))
}

/// What a tree holds: path → mode, kind and object (what `ls-tree` says before the tab).
pub(crate) type Tree = BTreeMap<PathBuf, String>;

/// The files of the commit `commit` with what each is.
fn tree_of(git: &Git, vault: &Path, commit: &str) -> Result<Tree, String> {
    let listed = git.ok(vault, args!["ls-tree", "-r", "-z", commit])?;
    let mut tree = Tree::new();
    for entry in listed.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let (what, path) = names::ls_entry(entry)?;
        tree.insert(path, what);
    }
    Ok(tree)
}

/// SYNC-143, pure: the names of the result of taking `theirs` into `head` (what a merge, and so also a fast-forward, a rebase and a reset, leaves), from the three trees. A name is in
/// it when both sides have it; or when only one side has it and the base does not (it is new), or that side changed it since the base (the merge keeps a changed file that the other
/// side deleted). Without a base every name of either side counts.
pub(crate) fn result_names(base: Option<&Tree>, head: &Tree, theirs: &Tree) -> Vec<PathBuf> {
    let survives = |name: &PathBuf, what: &String| base.is_none_or(|b| b.get(name) != Some(what));
    let mut out: Vec<PathBuf> = vec![];
    for (name, mine) in head {
        if theirs.contains_key(name) || survives(name, mine) {
            out.push(name.clone());
        }
    }
    for (name, what) in theirs {
        if !head.contains_key(name) && survives(name, what) {
            out.push(name.clone());
        }
    }
    out.sort();
    out
}

/// The trees of a few commits, each read once.
#[derive(Default)]
struct Trees(BTreeMap<String, Rc<Tree>>);

impl Trees {
    fn of(&mut self, git: &Git, vault: &Path, commit: &str) -> Result<Rc<Tree>, String> {
        if let Some(known) = self.0.get(commit) {
            return Ok(known.clone());
        }
        let tree = Rc::new(tree_of(git, vault, commit)?);
        self.0.insert(commit.to_string(), tree.clone());
        Ok(tree)
    }
}

/// The names of the result of taking `theirs` into `local` (`local` None: no commit yet, the result is `theirs`).
fn names_of_result(git: &Git, vault: &Path, local: Option<&str>, theirs: &str) -> Result<Vec<PathBuf>, String> {
    let mut trees = Trees::default();
    let theirs_tree = trees.of(git, vault, theirs)?;
    let Some(local) = local else { return Ok(theirs_tree.keys().cloned().collect()) };
    let head = trees.of(git, vault, local)?;
    let base = git.run(vault, args!["merge-base", local, theirs])?;
    let base = if base.ok { Some(trees.of(git, vault, &base.text())?) } else { None };
    Ok(result_names(base.as_deref(), &head, &theirs_tree))
}

/// The words for a person when the disk takes two names as one (one function, like `names::refuse_unholdable`): what happened, that nothing was changed, where the notes are safe
/// and what to do. `held`: both names are in `HEAD` already, so no commit holds a change of the one file, which stays as it is.
pub fn words(first: &Path, second: &Path, held: bool) -> String {
    let saved =
        if held { "Your other local changes are in the last commit; what was changed in this one file is in no commit, it is only in the file here, and the file was left as it is." } else { "Your local changes are in the last commit." };
    format!(
        "this disk takes the names “{}” and “{}” as one name, so only one of the two notes could be kept here. Nothing here was changed. {saved} Both notes are safe on the devices that can hold both. Rename one of them there so that the names differ in more than upper and lower case (or in the form of an accent), or, if only one of the two is on this device, rename it here; then sync again",
        names::show(first),
        names::show(second)
    )
}

/// The error for `pairs` (not empty): a pair whose two names `local` holds already is reported first (its words say the one file is in no commit), so that it is never hidden behind another.
fn refuse_pairs(git: &Git, vault: &Path, local: Option<&str>, pairs: &[Pair]) -> Result<(), String> {
    let Some(first) = pairs.first() else { return Ok(()) };
    let held: BTreeSet<PathBuf> = match local {
        Some(l) => tree_of(git, vault, l)?.into_keys().collect(),
        None => BTreeSet::new(),
    };
    let old = pairs.iter().find(|p| held.contains(&p.first) && held.contains(&p.second));
    let pair = old.unwrap_or(first);
    Err(words(&pair.first, &pair.second, old.is_some()))
}

/// SYNC-143: an error with the words, before anything is touched, when the result of taking `theirs` into `local` holds two names that the disk takes as one. `theirs` None: the
/// result is `local` itself (no remote, or an empty one); both None: nothing is there.
pub(crate) fn refuse_result(git: &Git, vault: &Path, local: Option<&str>, theirs: Option<&str>) -> Result<(), String> {
    let result: Vec<PathBuf> = match (local, theirs) {
        (None, None) => return Ok(()),
        (Some(l), None) => tree_of(git, vault, l)?.into_keys().collect(),
        (l, Some(t)) => names_of_result(git, vault, l, t)?,
    };
    // SYNC-204: before the disk is asked about any of them
    names::refuse_git_folder(&result)?;
    refuse_pairs(git, vault, local, &pairs_among(vault, &result))
}

/// SYNC-143, for a rewrite of the history that is about to be taken in (`purge::adopt`: it scrubs files, commits and may rebase or reset): a pair in `HEAD` stops it, also when the
/// result would have none (rare, and the rewrite is not built to carry a pair through it), and so does a pair in the result.
pub(crate) fn refuse_adopt(git: &Git, vault: &Path, theirs: &str) -> Result<(), String> {
    if let Some(pair) = head_pairs(git, vault)?.first() {
        return Err(words(&pair.first, &pair.second, true));
    }
    refuse_result(git, vault, rev(git, vault, "HEAD")?.as_deref(), Some(theirs))
}

/// The pairs that `HEAD` holds already (a clone, an older Shale, a vault moved to this disk); none without a commit.
pub(crate) fn head_pairs(git: &Git, vault: &Path) -> Result<Vec<Pair>, String> {
    let Some(head) = rev(git, vault, "HEAD")? else { return Ok(vec![]) };
    let tree = tree_of(git, vault, &head)?;
    let all: Vec<PathBuf> = tree.into_keys().collect();
    Ok(pairs_among(vault, &all))
}

/// The names of the pairs that `HEAD` holds: what no commit may take.
pub(crate) fn head_pair_names(git: &Git, vault: &Path) -> Result<Vec<PathBuf>, String> {
    Ok(members(&head_pairs(git, vault)?))
}

/// Take `wanted` out of the index of git: what was staged for them goes back to `HEAD`. No file is touched.
pub(crate) fn unstage(git: &Git, vault: &Path, wanted: &[PathBuf]) -> Result<(), String> {
    for chunk in wanted.chunks(100) {
        let mut a: Vec<OsString> = ["reset", "-q", "--"].iter().map(OsString::from).collect();
        a.extend(chunk.iter().map(|p| names::literal(p)));
        let a: Vec<&OsStr> = a.iter().map(OsString::as_os_str).collect();
        git.ok(vault, &a)?;
    }
    Ok(())
}

/// The names of `names` that exist now as plain files (found under that name, whatever file it is on a disk that takes two names as one). A link is an error: nothing is known
/// about it, and the sync stops before a file is removed.
pub(crate) fn present_files(vault: &Path, wanted: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut found = vec![];
    for name in wanted {
        match std::fs::symlink_metadata(vault.join(name)) {
            Ok(m) if m.file_type().is_symlink() => return Err(format!("“{}” is a link, and a pair of names that this disk takes as one is in the way of a merge; the sync stops so that nothing is replaced", names::show(name))),
            Ok(m) if m.is_file() => found.push(name.clone()),
            // (a folder: the names below it are the files)
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("could not look at “{}”: {e}", names::show(name))),
        }
    }
    Ok(found)
}

/// For each member of a pair the members of its group (the names that are one with it, through any pairs).
fn groups_of(pairs: &[Pair]) -> HashMap<PathBuf, Vec<PathBuf>> {
    let mut groups: Vec<Vec<PathBuf>> = vec![];
    for pair in pairs {
        let at: Vec<usize> = (0..groups.len()).filter(|i| groups[*i].contains(&pair.first) || groups[*i].contains(&pair.second)).collect();
        let mut merged: Vec<PathBuf> = vec![pair.first.clone(), pair.second.clone()];
        for i in at.iter().rev() {
            merged.extend(groups.remove(*i));
        }
        merged.sort();
        merged.dedup();
        groups.push(merged);
    }
    groups.iter().flat_map(|g| g.iter().map(|m| (m.clone(), g.clone()))).collect()
}

/// The text `HEAD` has under `name`, as a file would hold it (an LFS pointer whose file this repository holds is the file); None when `HEAD` has none.
fn head_text(git: &Git, vault: &Path, name: &Path) -> Result<Option<Vec<u8>>, String> {
    let o = git.run(vault, args!["rev-parse", "--verify", "--quiet", names::rev_path("HEAD", name)])?;
    if !o.ok {
        return Ok(None);
    }
    Ok(Some(lfs::expand(git, vault, git.ok(vault, args!["cat-file", "blob", o.text()])?.stdout)))
}

/// SYNC-143, before the merge that takes a renamed pair in: the one file that stands for the names of `files` is read; unless its bytes are exactly the text `HEAD` has under a
/// name of its group (in doubt a copy is better), they are kept as a conflict copy next to it (new copies are added to `copies`, which the report names). Only when every copy is
/// made, are the files removed (git takes a missing file as no obstacle, and writes what the merge changes), each by [`remove_after_move`], which loses no save of another program.
/// A copy that cannot be written stops everything before any file is removed.
pub(crate) fn release(git: &Git, vault: &Path, stamp: &str, pairs: &[Pair], files: &[PathBuf], copies: &mut Vec<(PathBuf, PathBuf)>) -> Result<(), String> {
    let groups = groups_of(pairs);
    let mut roots: Vec<PathBuf> = vec![];
    let mut read: Vec<(PathBuf, Vec<u8>)> = vec![];
    for file in files {
        // (the second name of a one-file disk reads the same file: its text is the copy that exists already)
        let mine = incoming::read_plain(vault, file)?;
        let mut known: Vec<Vec<u8>> = vec![];
        for member in groups.get(file).map(Vec::as_slice).unwrap_or(&[]) {
            known.extend(head_text(git, vault, member)?);
        }
        if let Some(Kept { file, copy, new }) = incoming::keep_unless_known(vault, stamp, file, mine.clone(), &known, &mut roots)? {
            if new {
                copies.push((file, copy));
            }
        }
        read.push((file.clone(), mine));
    }
    for (file, bytes) in read {
        remove_after_move(vault, stamp, &file, &bytes, &mut roots, copies)?;
    }
    Ok(())
}

/// Remove the file `file` that was read as `bytes` without losing a save that another program makes at any moment: the file is first **moved** (`rename_noreplace`) to a free
/// conflict name next to it and the moved file is read; with exactly `bytes` it is deleted, with other bytes (or when it cannot be read or deleted) it is moved back under its own name,
/// and when that name is taken by now, or the move back fails, the moved file **stays as the conflict copy** (in `copies`, so the report names it) and the error says so. A conflict name
/// is visible, cleaned by nothing and committed by the next sync, which a hidden `.shale-tmp-` name or a place in the git folder (maybe another file system) is not: a cut-off between
/// the move and the delete loses nothing and needs no note, at worst one copy too many. A name that is missing is the same file as an earlier name (a one-file disk): nothing to do. If the move
/// itself fails, the file is untouched and that is the error.
fn remove_after_move(vault: &Path, stamp: &str, file: &Path, bytes: &[u8], roots: &mut Vec<PathBuf>, copies: &mut Vec<(PathBuf, PathBuf)>) -> Result<(), String> {
    let from = vault.join(file);
    if matches!(std::fs::symlink_metadata(&from), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
        return Ok(());
    }
    #[cfg(all(test, target_os = "linux"))]
    tests_moment::reach(tests_moment::Moment::BeforeMove)?;
    let Some(aside) = move_aside(vault, stamp, file, roots)? else { return Ok(()) };
    #[cfg(all(test, target_os = "linux"))]
    tests_moment::reach(tests_moment::Moment::AfterMove)?;
    if incoming::read_plain(vault, &aside).is_ok_and(|now| now == bytes) && std::fs::remove_file(vault.join(&aside)).is_ok() {
        return Ok(());
    }
    #[cfg(all(test, target_os = "linux"))]
    tests_moment::reach(tests_moment::Moment::BeforePutBack)?;
    let shown = names::show(file);
    match crate::fsutil::rename_noreplace(&vault.join(&aside), &from) {
        Ok(()) => Err(format!("“{shown}” changed while the merge was being made ready, or could not be removed; nothing was removed, the next sync tries again")),
        Err(_) => {
            copies.push((file.to_path_buf(), aside.clone()));
            Err(format!("“{shown}” changed while the merge was being made ready and something else is under its name now; nothing was lost: the file is kept as “{}”", names::show(&aside)))
        }
    }
}

/// Move `file` to the first free conflict name next to it; None when it is gone meanwhile. A name that is taken by now (`AlreadyExists`) is skipped. A failed move is an error and the file is untouched.
fn move_aside(vault: &Path, stamp: &str, file: &Path, roots: &mut Vec<PathBuf>) -> Result<Option<PathBuf>, String> {
    loop {
        let to = conflict_name(file, stamp, |p| std::fs::symlink_metadata(vault.join(p)).is_ok() || roots.iter().any(|r| r == p));
        let abs = crate::vault::write_path(vault, &vault.join(&to)).map_err(|e| e.to_string())?;
        match crate::fsutil::rename_noreplace(&vault.join(file), &abs) {
            Ok(()) => {
                roots.push(to.clone());
                return Ok(Some(to));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => roots.push(to),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("could not move “{}” aside before the merge: {e}; it is as it was", names::show(file))),
        }
    }
}

/// Every name of `names` that the index holds and that is missing on disk is written again from the index (`git checkout-index`, LFS filters included): the one file that was
/// removed before a merge, and what the merge left in the index unchanged and so did not write. A name that is found on disk (any file under that name) or is not in the index is left alone.
/// Never with `-f`: a file that another program made between the look and the call stays as it is (git says "already exists" and the disk is looked at again); a name that is still missing
/// after a failure is git's error.
pub(crate) fn write_missing(git: &Git, vault: &Path, names_wanted: &[PathBuf]) -> Result<(), String> {
    if names_wanted.is_empty() {
        return Ok(());
    }
    let listed = git.ok(vault, args!["ls-files", "-z", "--stage"])?;
    let mut staged: BTreeSet<PathBuf> = BTreeSet::new();
    for entry in listed.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let (what, path) = names::ls_entry(entry)?;
        if what.ends_with(" 0") {
            staged.insert(path);
        }
    }
    for name in names_wanted.iter().filter(|n| staged.contains(*n)) {
        match std::fs::symlink_metadata(vault.join(name)) {
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("could not look at “{}”: {e}", names::show(name))),
        }
        #[cfg(all(test, target_os = "linux"))]
        tests_moment::reach(tests_moment::Moment::BeforeCheckout)?;
        let o = git.run(vault, args!["checkout-index", "--", names::arg(name)])?;
        if !o.ok && matches!(std::fs::symlink_metadata(vault.join(name)), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
            return Err(format!("git checkout-index: {}", o.stderr));
        }
    }
    Ok(())
}

/// Moments at which another program may save, for the tests: a closure per moment (it may write a file, or fail to stand for a program that ends there); all are cleared when the guard drops.
#[cfg(all(test, target_os = "linux"))]
pub(crate) mod tests_moment {
    use std::cell::RefCell;

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Moment {
        /// `remove_after_move`: before the file is moved aside
        BeforeMove,
        /// after the move, before the moved file is read
        AfterMove,
        /// before the moved file is put back
        BeforePutBack,
        /// `write_missing`: after the look at the disk, before `git checkout-index`
        BeforeCheckout,
    }

    type Hook = Box<dyn FnOnce() -> Result<(), String>>;

    thread_local!(static HOOKS: RefCell<Vec<(Moment, Hook)>> = const { RefCell::new(Vec::new()) });

    /// Until this is dropped, the next time `moment` is reached `hook` runs once; an error of it is the error of the step.
    pub(crate) struct Armed;

    pub(crate) fn arm(moment: Moment, hook: impl FnOnce() -> Result<(), String> + 'static) -> Armed {
        HOOKS.with(|h| h.borrow_mut().push((moment, Box::new(hook))));
        Armed
    }

    impl Drop for Armed {
        fn drop(&mut self) {
            HOOKS.with(|h| h.borrow_mut().clear());
        }
    }

    pub(super) fn reach(moment: Moment) -> Result<(), String> {
        let hook = HOOKS.with(|h| {
            let mut all = h.borrow_mut();
            all.iter().position(|(m, _)| *m == moment).map(|i| all.remove(i).1)
        });
        hook.map_or(Ok(()), |f| f())
    }
}

/// The answer of the disk, for the tests of a sync: a closure instead of the temporary folder (a disk of Linux holds both names, so a test makes it say what a Mac would, and
/// removes the one file that a Mac could not hold from the disk itself).
#[cfg(all(test, target_os = "linux"))]
pub(crate) mod tests_disk {
    use std::cell::RefCell;
    use std::ffi::OsStr;
    use std::path::Path;
    use std::rc::Rc;

    type Answer = Rc<dyn Fn(&Path, &OsStr, &OsStr) -> bool>;

    thread_local!(static ANSWER: RefCell<Option<Answer>> = const { RefCell::new(None) });

    /// Until this is dropped, the disk of this thread answers with `answer`.
    pub(crate) struct Armed;

    pub(crate) fn arm(answer: impl Fn(&Path, &OsStr, &OsStr) -> bool + 'static) -> Armed {
        ANSWER.with(|a| *a.borrow_mut() = Some(Rc::new(answer)));
        Armed
    }

    impl Drop for Armed {
        fn drop(&mut self) {
            ANSWER.with(|a| *a.borrow_mut() = None);
        }
    }

    pub(super) fn answer(dir: &Path, a: &OsStr, b: &OsStr) -> Option<bool> {
        let held = ANSWER.with(|slot| slot.borrow().clone());
        held.map(|f| f(dir, a, b))
    }
}
