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

use super::cycle::{digest_bytes, Report};
use crate::git::{self, Options};
use crate::vault::{replace_file_bytes, BytesWrite, NOTE_TRIES};
use std::io;
use std::path::{Path, PathBuf};

/// Why the files of a conflict could not be settled, and whether the merge may be undone (`integrate`).
#[derive(Debug)]
pub(super) struct Failed {
    pub message: String,
    /// A path whose file holds a text that is kept nowhere else (not git's, not ours, no copy made of it yet): `git merge --abort` would put the commit's text over
    /// it, so the merge is left as it is, with its note, for the next sync to keep that text first (SYNC-124).
    pub unkept: Option<String>,
}

impl From<String> for Failed {
    fn from(message: String) -> Self {
        Failed { message, unkept: None }
    }
}

impl From<&str> for Failed {
    fn from(message: &str) -> Self {
        Failed::from(message.to_string())
    }
}

/// What `resolve` has made so far: the files to add to the merge commit, the names taken by copies, and the report.
pub(super) struct Made<'a> {
    pub vault: &'a Path,
    pub opts: &'a Options,
    /// the files (copies, the paths themselves) the merge commit gets
    pub add: Vec<String>,
    /// the names of the copies made in this run, taken even before a file is there
    pub taken: Vec<PathBuf>,
    pub report: &'a mut Report,
}

impl Made<'_> {
    /// A copy of the text of `path` that was made: in the commit and in the report.
    fn kept(&mut self, path: &str, copy: PathBuf) {
        self.add.push(copy.to_string_lossy().into_owned());
        self.report.conflicts.push((PathBuf::from(path), copy.clone()));
        self.taken.push(copy);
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
pub(super) fn settle(made: &mut Made, path: &str, seen: Option<u64>, wanted: &Wanted) -> Result<(), Failed> {
    let abs = crate::vault::write_path(made.vault, &made.vault.join(path)).map_err(|e| e.to_string())?;
    let mut kept: Vec<Vec<u8>> = vec![];
    // the file holds a text that this run has not read, or has read and not kept
    let mut unkept = false;
    let stuck = |message: String, unkept: bool| Failed { message, unkept: unkept.then(|| path.to_string()) };
    for _ in 0..NOTE_TRIES {
        let now = read_current(&abs).map_err(|e| stuck(e, unkept))?;
        if let Some(bytes) = &now {
            // SYNC-126: a text that was put in this file since git's merge ended is kept as a copy before anything is written
            if seen != Some(digest_bytes(bytes)) && !kept.contains(bytes) {
                let why = format!("could not keep your changes of “{path}” as a copy");
                let copy = keep_copy(made, path, bytes, &why).map_err(|e| stuck(e, true))?;
                made.kept(path, copy);
                kept.push(bytes.clone());
                unkept = false;
            }
        }
        let Some(want) = &wanted.bytes else { return Ok(()) };
        let done = match now {
            Some(read) => match replace_file_bytes(made.vault, Path::new(path), &read, want) {
                Ok(BytesWrite::Written) => true,
                Ok(BytesWrite::Changed { copy }) => {
                    // their version is at the path, unread: the next round reads it (a third version that the replace kept is a copy already)
                    unkept = true;
                    if let Some(copy) = copy {
                        made.kept(path, copy);
                    }
                    false
                }
                // deleted since the read: made anew below
                Err(e) if e.kind() == io::ErrorKind::NotFound => create_again(&abs, want, &mut unkept).map_err(|e| stuck(e, unkept))?,
                Err(e) => return Err(stuck(e.to_string(), unkept)),
            },
            None => create_again(&abs, want, &mut unkept).map_err(|e| stuck(e, unkept))?,
        };
        if done {
            return keep_ours(made, path, wanted).map_err(Failed::from);
        }
    }
    Err(stuck(format!("“{path}” was changed by another program again and again while the conflict was settled ({NOTE_TRIES} tries); its newest text is in the file and was not replaced"), unkept))
}

/// The copy of our side, after the path holds the text of the other side.
fn keep_ours(made: &mut Made, path: &str, wanted: &Wanted) -> Result<(), String> {
    if let Some(ours) = &wanted.ours_copy {
        let copy = keep_copy(made, path, ours, &format!("could not write the conflict copy of “{path}”"))?;
        made.kept(path, copy);
    }
    Ok(())
}

/// The file is not there: make it (never over a file). True: it is there with the wanted text. False: a file appeared since (`unkept`: its text was not read), the
/// caller goes round again.
fn create_again(abs: &Path, want: &[u8], unkept: &mut bool) -> Result<bool, String> {
    match crate::fsutil::create_new(abs, want) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            *unkept = true;
            Ok(false)
        }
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
