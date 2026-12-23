//! The file of one path that the sync's merge left in conflict (SYNC-008, SYNC-009, SYNC-126, #1432): what the sync puts at the path, and what it keeps as conflict
//! copies, so that a text another program or computer writes into the file meanwhile is never lost.
//!
//! `resolve` has computed everything git has to say about the path (the bytes wanted at it, our side as a copy) before it comes here, so the file is touched only in
//! this module, in a loop of at most [`NOTE_TRIES`]: the file is read once, a text that is not what git left (and not one kept in this loop already) is kept as
//! `Name (conflict …).ext`, and the wanted bytes replace the file **only if it still holds exactly the bytes that were read** (`vault::replace_file_bytes`: the two
//! files are exchanged and the one that came out is looked at). A file that changed meanwhile is read again, so its newest text is kept too; a copy that the replace
//! made of a third version is reported like the others.
//!
//! A file that is not there (git left none, or another program deleted it since the read) is made with `create_new`, never as "unchanged": both sides of the conflict
//! hold changes that the deletion did not know, and a changed version beats a deletion (SYNC-009). A name that was found free for a copy and is taken by the time the
//! copy is made gets the next number.
//!
//! Whether the merge may be undone after a failure is not tracked here step by step: `first_unkept` looks at every conflicted file right before the undo (SYNC-124).
//! A copied text is safe there only because the copies were taken out of git's index and checked before the abort (`copy_undo`): `git merge --abort` deletes a file that is
//! in the index and not in `HEAD`, and every copy made in this run is such a file once `git add` has run (#1432). A copy of our side that an earlier try made is used again
//! when it holds exactly our text (`keep_ours`), so a sync that is undone and tried again makes no second copy of it.

use super::cycle::{digest_bytes, Report};
use crate::git::{self, names, Options};
use crate::vault::{replace_file_bytes, BytesWrite, NOTE_TRIES};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// Why `resolve` failed, and whether the merge may be undone (`integrate`).
#[derive(Debug)]
pub(super) struct Failed {
    pub message: String,
    /// A path whose file holds a text that is kept nowhere else (not git's, not a copy, not what this run wrote there): `git merge --abort` would put the commit's text
    /// over it, so the merge is left as it is, with its note, for the next sync to keep that text first (SYNC-124). Decided by [`first_unkept`], once, by looking at
    /// the files right before the undo, not by what each step knew.
    pub unkept: Option<PathBuf>,
    /// The copies made in this run (`Made::taken`): the undo takes them out of git's index first, and shows that, before `git merge --abort` (`copy_undo`).
    pub copies: Vec<PathBuf>,
    /// The copies of our side that an earlier try made and this run used again (`Made::reused`).
    pub reused: Vec<PathBuf>,
    /// The waiting files made in this run, with their bytes (`Made::waiting`): an undone merge removes them (PPL-062).
    pub waiting: Vec<(PathBuf, Vec<u8>)>,
    /// What the last look before the abort needs (`first_unkept` again, after the copies are out of the index).
    pub recheck: Box<Recheck>,
}

/// What [`first_unkept`] looks at, kept for a second look right before the undo (#1432): the undo takes the copies out of the index first, and the look that decides
/// whether to abort is the last thing before the abort.
#[derive(Debug)]
pub(super) struct Recheck {
    vault: PathBuf,
    safe: BTreeMap<PathBuf, Vec<u64>>,
    seen: BTreeMap<PathBuf, Option<u64>>,
    unmerged: Vec<PathBuf>,
}

impl Failed {
    /// A failure with no conflict behind it (a clean merge whose check or commit failed, #1465): no copy was made and no file holds a text of ours that the undo could replace.
    pub(super) fn plain(vault: &Path, message: String) -> Failed {
        let recheck = Recheck { vault: vault.to_path_buf(), safe: BTreeMap::new(), seen: BTreeMap::new(), unmerged: vec![] };
        Failed { message, unkept: None, copies: vec![], reused: vec![], waiting: vec![], recheck: Box::new(recheck) }
    }
}

impl Recheck {
    pub(super) fn of(made: &Made, seen: &BTreeMap<PathBuf, Option<u64>>, unmerged: &[PathBuf]) -> Recheck {
        Recheck { vault: made.vault.to_path_buf(), safe: made.safe.clone(), seen: seen.clone(), unmerged: unmerged.to_vec() }
    }

    /// [`first_unkept`], by looking at the files now.
    pub(super) fn first_unkept(&self) -> Option<PathBuf> {
        look(&self.vault, &self.safe, &self.seen, &self.unmerged)
    }
}

/// What `resolve` has made so far: the files to add to the merge commit, the names taken by copies, the report, and the texts that an undo may overwrite.
pub(super) struct Made<'a> {
    /// the lock on the vault's files, held by the caller (SYNC-160)
    pub tree: &'a crate::git::TreeGuard,
    pub vault: &'a Path,
    pub opts: &'a Options,
    /// the files (copies, the paths themselves) the merge commit gets
    pub add: Vec<PathBuf>,
    /// the names of the copies made in this run, taken even before a file is there; unlike `add` it is never emptied, the undo takes these out of git's index
    pub taken: Vec<PathBuf>,
    /// the copies of our side that an earlier try made and that this run used again (not made in this run, so not in `taken`; they may be in `HEAD` already)
    pub reused: Vec<PathBuf>,
    /// the waiting files written in this run (PPL-062)
    pub waiting: Vec<(PathBuf, Vec<u8>)>,
    /// the paths git left in conflict in this merge (`merge_fingerprints`): no copy of ours is taken from one of them
    pub conflicted: &'a BTreeMap<PathBuf, Option<u64>>,
    /// per path: the digests of the texts that `git merge --abort` may put the commit's text over, because they are kept: every text that was made a copy (safe
    /// **only** because the copies are taken out of git's index and checked before the abort, `copy_undo`; else the abort deletes the copy), and the
    /// text this run wrote at the path (what git left, `seen`, is added by [`first_unkept`])
    pub safe: BTreeMap<PathBuf, Vec<u64>>,
    pub report: &'a mut Report,
}

impl Made<'_> {
    /// A copy of the text of `path` that was made: in the commit and in the report.
    fn kept(&mut self, path: &Path, copy: PathBuf) {
        self.add.push(copy.clone());
        self.report.conflicts.push((path.to_path_buf(), copy.clone()));
        self.taken.push(copy);
    }

    /// A copy of our side that an earlier try made, used again: in the commit and in the report like a new one, but not in `taken` (it was not made in this run).
    fn kept_again(&mut self, path: &Path, copy: PathBuf) {
        self.add.push(copy.clone());
        self.report.conflicts.push((path.to_path_buf(), copy.clone()));
        self.reused.push(copy);
    }

    /// The file at `path` may hold `bytes` when the merge is undone: they are kept as a copy (which the undo takes out of the index first), or are what this run wrote there.
    fn safe_text(&mut self, path: &Path, bytes: &[u8]) {
        self.safe.entry(path.to_path_buf()).or_default().push(digest_bytes(bytes));
    }
}

/// The first of `paths` (the paths git left in conflict, `seen`, and the ones `resolve` listed as unmerged) whose file holds a text that the undo of the merge
/// (`git merge --abort`, which puts the commit's text over every conflicted path) would destroy, by looking at the files now. Safe: the file is not there (the abort
/// only brings the commit's text back), or is a plain file whose digest is what git left (`seen`), a text kept as a copy or what this run wrote
/// (`made.safe`). Not safe: any other text, a file that cannot be looked at or read, and something that is not a plain file where git had left one. This replaces
/// the bookkeeping of each step: an edit of a path that is not settled yet, or of one that was settled already, counts as much as the one of the path that failed.
/// **A text kept as a copy is safe only because the undo takes the copies out of git's index and checks that before the abort** (`copy_undo`, #1432): the abort deletes a
/// file that is in the index and not in `HEAD`, and the copy of an edit is such a file after `git add`. So this look is the last thing before the abort, after that
/// (`Recheck::first_unkept`); what stays open is the few microseconds between it and the abort: a program that saves in that moment is not seen (no lock can keep
/// another program from saving).
pub(super) fn first_unkept(made: &Made, seen: &BTreeMap<PathBuf, Option<u64>>, unmerged: &[PathBuf]) -> Option<PathBuf> {
    look(made.vault, &made.safe, seen, unmerged)
}

fn look(vault: &Path, safe: &BTreeMap<PathBuf, Vec<u64>>, seen: &BTreeMap<PathBuf, Option<u64>>, unmerged: &[PathBuf]) -> Option<PathBuf> {
    let mut paths: Vec<&PathBuf> = seen.keys().chain(unmerged).collect();
    paths.sort();
    paths.dedup();
    paths.into_iter().find(|path| !overwritable(vault, safe, path, seen.get(*path).copied().flatten())).cloned()
}

/// May the undo put the commit's text over the file at `path`? See [`first_unkept`].
fn overwritable(vault: &Path, safe: &BTreeMap<PathBuf, Vec<u64>>, path: &Path, left: Option<u64>) -> bool {
    let abs = vault.join(path);
    match std::fs::symlink_metadata(&abs) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return true,
        Err(_) => return false,
        // a link or a folder where git had left a plain file is somebody's change; where it left none, there is no text of ours in it
        Ok(m) if !m.is_file() => return left.is_none(),
        Ok(_) => {}
    }
    match crate::fsutil::read(&abs) {
        Ok(bytes) => {
            let digest = digest_bytes(&bytes);
            left == Some(digest) || safe.get(path).is_some_and(|d| d.contains(&digest))
        }
        Err(e) => e.kind() == io::ErrorKind::NotFound,
    }
}

/// What git has to say about one conflicted path, all of it computed before the file is touched.
pub(super) struct Wanted {
    /// The bytes wanted at the path; None: nothing (both sides deleted it).
    pub bytes: Option<Vec<u8>>,
    /// Our side, to be kept as a conflict copy next to the path.
    pub ours_copy: Option<Vec<u8>>,
}

/// The file `path` of a merge conflict, as described in the module. `seen` is the digest of what git left in the file when its merge ended (None: no plain file).
/// What `made` learns on the way (`safe`) is what `first_unkept` needs; an error here is a plain message.
pub(super) fn settle(made: &mut Made, path: &Path, seen: Option<u64>, wanted: &Wanted) -> Result<(), String> {
    let abs = crate::vault::write_path(made.vault, &made.vault.join(path)).map_err(|e| e.to_string())?;
    let shown = names::show(path);
    let mut kept: Vec<Vec<u8>> = vec![];
    for _ in 0..NOTE_TRIES {
        let now = read_current(&abs)?;
        if let Some(bytes) = &now {
            // SYNC-126: a text that was put in this file since git's merge ended is kept as a copy before anything is written
            if seen != Some(digest_bytes(bytes)) && !kept.contains(bytes) {
                let why = format!("could not keep your changes of “{shown}” as a copy");
                let copy = keep_copy(made, path, bytes, &why)?;
                made.kept(path, copy);
                made.safe_text(path, bytes);
                kept.push(bytes.clone());
            }
        }
        let Some(want) = &wanted.bytes else { return Ok(()) };
        let done = match now {
            Some(read) => match replace_file_bytes(made.tree, made.vault, path, &read, want) {
                Ok(BytesWrite::Written) => true,
                Ok(BytesWrite::Changed { copy }) => {
                    // their version is at the path, unread: the next round reads it (a third version that the replace kept is a copy already)
                    if let Some(copy) = copy {
                        made.kept(path, copy);
                    }
                    false
                }
                // deleted since the read: made anew below
                Err(e) if e.kind() == io::ErrorKind::NotFound => create_again(&abs, want)?,
                Err(e) => return Err(e.to_string()),
            },
            None => create_again(&abs, want)?,
        };
        if done {
            made.safe_text(path, want);
            return keep_ours(made, path, wanted);
        }
    }
    Err(format!("“{shown}” was changed by another program again and again while the conflict was settled ({NOTE_TRIES} tries); its newest text is in the file and was not replaced"))
}

/// The copy of our side, after the path holds the text of the other side. A conflict copy of the path that holds exactly our text already (an earlier try of this sync
/// made it, then the merge was undone, and the next sync committed it) is used again and reported like a new one, so a sync that is undone and tried again makes no
/// second copy of our side (#1432). Only this copy is reused, never the copy of an edit. Our side's text is in `HEAD` too, so nothing can be lost by the reuse.
fn keep_ours(made: &mut Made, path: &Path, wanted: &Wanted) -> Result<(), String> {
    if let Some(ours) = &wanted.ours_copy {
        if let Some(again) = same_copy(made, path, ours) {
            made.kept_again(path, again);
            return Ok(());
        }
        let copy = keep_copy(made, path, ours, &format!("could not write the conflict copy of “{}”", names::show(path)))?;
        made.kept(path, copy);
    }
    Ok(())
}

/// A conflict copy next to `path` (any stamp) that is a plain file with exactly `bytes`, is no path that git left in conflict in this merge (compared without regard to
/// case) and was not made in this run.
fn same_copy(made: &Made, path: &Path, bytes: &[u8]) -> Option<PathBuf> {
    git::incoming::conflict_siblings(made.vault, path).into_iter().find(|p| {
        let lower = names::show(p).to_lowercase();
        let plain = std::fs::symlink_metadata(made.vault.join(p)).is_ok_and(|m| m.is_file());
        plain && !made.conflicted.keys().any(|c| names::show(c).to_lowercase() == lower) && !made.taken.contains(p) && !made.reused.contains(p) && crate::fsutil::read(made.vault.join(p)).ok().as_deref() == Some(bytes)
    })
}

/// The file is not there: make it (never over a file). True: it is there with the wanted text. False: a file appeared since (its text is not read), the caller goes
/// round again.
fn create_again(abs: &Path, want: &[u8]) -> Result<bool, String> {
    match crate::fsutil::create_new(abs, want) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

/// The bytes of the file at `abs`, None when it is not there. Anything but a plain file is an error (a link is never read through).
pub(super) fn read_current(abs: &Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::symlink_metadata(abs) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("could not look at “{}”: {e}", abs.display())),
        Ok(m) if !m.is_file() => return Err(format!("“{}” is not a plain file", abs.display())),
        Ok(_) => {}
    }
    match crate::fsutil::read(abs) {
        Ok(bytes) => Ok(Some(bytes)),
        // gone between the look and the read
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Write `bytes` as the conflict copy of `path`: the next free `conflict_name`, made with `create_new` (never over a file, never through a link). A name that was free
/// when it was chosen and is taken by the time the copy is made (another program, another computer) gets the next number. `why` starts the error.
fn keep_copy(made: &Made, path: &Path, bytes: &[u8], why: &str) -> Result<PathBuf, String> {
    let mut tried: Vec<PathBuf> = vec![];
    loop {
        let copy = git::conflict_name(path, &made.opts.stamp, |p| std::fs::symlink_metadata(made.vault.join(p)).is_ok() || made.taken.iter().any(|x| x == p) || tried.iter().any(|x| x == p));
        let abs = crate::vault::write_path(made.vault, &made.vault.join(&copy)).map_err(|e| e.to_string())?;
        match crate::fsutil::create_new(&abs, bytes) {
            Ok(()) => return Ok(copy),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => tried.push(copy),
            Err(e) => return Err(format!("{why}: {e}")),
        }
    }
}
