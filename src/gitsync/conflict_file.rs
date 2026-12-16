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

use super::cycle::{digest_bytes, Report};
use crate::git::{self, Options};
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
    pub unkept: Option<String>,
}

/// What `resolve` has made so far: the files to add to the merge commit, the names taken by copies, the report, and the texts that an undo may overwrite.
pub(super) struct Made<'a> {
    pub vault: &'a Path,
    pub opts: &'a Options,
    /// the files (copies, the paths themselves) the merge commit gets
    pub add: Vec<String>,
    /// the names of the copies made in this run, taken even before a file is there
    pub taken: Vec<PathBuf>,
    /// per path: the digests of the texts that `git merge --abort` may put the commit's text over, because they are kept: every text that was made a copy, and the
    /// text this run wrote at the path (what git left, `seen`, is added by [`first_unkept`])
    pub safe: BTreeMap<String, Vec<u64>>,
    pub report: &'a mut Report,
}

impl Made<'_> {
    /// A copy of the text of `path` that was made: in the commit and in the report.
    fn kept(&mut self, path: &str, copy: PathBuf) {
        self.add.push(copy.to_string_lossy().into_owned());
        self.report.conflicts.push((PathBuf::from(path), copy.clone()));
        self.taken.push(copy);
    }

    /// The file at `path` may hold `bytes` when the merge is undone: they are kept as a copy, or are what this run wrote there.
    fn safe_text(&mut self, path: &str, bytes: &[u8]) {
        self.safe.entry(path.to_string()).or_default().push(digest_bytes(bytes));
    }
}

/// The first of `paths` (the paths git left in conflict, `seen`, and the ones `resolve` listed as unmerged) whose file holds a text that the undo of the merge
/// (`git merge --abort`, which puts the commit's text over every conflicted path) would destroy, by looking at the files now. Safe: the file is not there (the abort
/// only brings the commit's text back), or is a plain file whose digest is what git left (`seen`), a text kept as a copy or what this run wrote
/// (`made.safe`). Not safe: any other text, a file that cannot be looked at or read, and something that is not a plain file where git had left one. This replaces
/// the bookkeeping of each step: an edit of a path that is not settled yet, or of one that was settled already, counts as much as the one of the path that failed.
/// What stays open is the few microseconds between this look and the abort: a program that saves in that moment is not seen (no lock can keep another
/// program from saving).
pub(super) fn first_unkept(made: &Made, seen: &BTreeMap<String, Option<u64>>, unmerged: &[String]) -> Option<String> {
    let mut paths: Vec<&String> = seen.keys().chain(unmerged).collect();
    paths.sort();
    paths.dedup();
    paths.into_iter().find(|path| !overwritable(made, path, seen.get(*path).copied().flatten())).cloned()
}

/// May the undo put the commit's text over the file at `path`? See [`first_unkept`].
fn overwritable(made: &Made, path: &str, left: Option<u64>) -> bool {
    let abs = made.vault.join(path);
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
            left == Some(digest) || made.safe.get(path).is_some_and(|d| d.contains(&digest))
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
pub(super) fn settle(made: &mut Made, path: &str, seen: Option<u64>, wanted: &Wanted) -> Result<(), String> {
    let abs = crate::vault::write_path(made.vault, &made.vault.join(path)).map_err(|e| e.to_string())?;
    let mut kept: Vec<Vec<u8>> = vec![];
    for _ in 0..NOTE_TRIES {
        let now = read_current(&abs)?;
        if let Some(bytes) = &now {
            // SYNC-126: a text that was put in this file since git's merge ended is kept as a copy before anything is written
            if seen != Some(digest_bytes(bytes)) && !kept.contains(bytes) {
                let why = format!("could not keep your changes of “{path}” as a copy");
                let copy = keep_copy(made, path, bytes, &why)?;
                made.kept(path, copy);
                made.safe_text(path, bytes);
                kept.push(bytes.clone());
            }
        }
        let Some(want) = &wanted.bytes else { return Ok(()) };
        let done = match now {
            Some(read) => match replace_file_bytes(made.vault, Path::new(path), &read, want) {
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
    Err(format!("“{path}” was changed by another program again and again while the conflict was settled ({NOTE_TRIES} tries); its newest text is in the file and was not replaced"))
}

/// The copy of our side, after the path holds the text of the other side.
fn keep_ours(made: &mut Made, path: &str, wanted: &Wanted) -> Result<(), String> {
    if let Some(ours) = &wanted.ours_copy {
        let copy = keep_copy(made, path, ours, &format!("could not write the conflict copy of “{path}”"))?;
        made.kept(path, copy);
    }
    Ok(())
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
fn read_current(abs: &Path) -> Result<Option<Vec<u8>>, String> {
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
fn keep_copy(made: &Made, path: &str, bytes: &[u8], why: &str) -> Result<PathBuf, String> {
    let mut tried: Vec<PathBuf> = vec![];
    loop {
        let copy = git::conflict_name(Path::new(path), &made.opts.stamp, |p| std::fs::symlink_metadata(made.vault.join(p)).is_ok() || made.taken.iter().any(|x| x == p) || tried.iter().any(|x| x == p));
        let abs = crate::vault::write_path(made.vault, &made.vault.join(&copy)).map_err(|e| e.to_string())?;
        match crate::fsutil::create_new(&abs, bytes) {
            Ok(()) => return Ok(copy),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => tried.push(copy),
            Err(e) => return Err(format!("{why}: {e}")),
        }
    }
}
