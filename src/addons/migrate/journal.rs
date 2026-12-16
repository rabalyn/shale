//! The journal of the move (ADDON-022, ADR-0058 §5.4, ADR-0003): a file in the vault's device-local
//! state ([`crate::device_local::local_dir`], so it is not part of the vault and never synced, ADR-0005) that says
//! what the running move has done, so that the next start can resume it before any sync runs.
//!
//! One line per step, **appended and synced before the step has an effect** that a crash could leave half done (ADDON-043, #1401): a line that
//! cannot be written means that the step is not taken.
//!
//! ```text
//! tmp <vault path>          a copy is being written there; a crash leaves a partial file
//! move <from> <to>          a rename of one note or file is about to be tried; what happened is read from the disk (below)
//! done <from> <to>          one note or file reached its new place (a file that crossed a mount: its copy is about to take its name, the original may remain)
//! file <note> <files folder> <from> <copy|move>   a file that goes with the note that is about to move to `note`, in one write with the note's `move` line
//! copy <from> <to> <note>   a file another note embeds is being copied for the moved `note` (an older line has no note); its original stays for good
//! ```
//!
//! A `move` line is read by what is on the disk when the journal is read: `to` there and `from` gone is a move that happened, its links are due;
//! `from` still there and `to` not is a move that never happened; both there is nothing this journal can claim (a `to` that was there for another
//! reason is never taken for it, and no original is removed because of it). The older lines (`done`, written after the step) are read as they were.
//! A `file` line counts only when its note moved: the plan does not look at a note below the addons folder any more, so without the line a stop between
//! a note and its files would leave the files in the old folder for good. Every record starts on a line of its own, also after a line a crash cut off.
//! A step of the move is either a rename that never replaces (atomic) or a copy that is checked
//! before it takes its name, so the original is never removed before its copy is whole. What a
//! crash can leave is a partial copy (`tmp`), which the next start removes, and a note whose links
//! were not all rewritten yet, which the next start repairs ([`Journal::open`] tells the pairs).

use super::plan::FileMove;
use super::retry::Retry;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The file in the device-local folder.
pub const FILE: &str = "addons-move.journal";

/// The temporary name of a copy that is being written next to its target.
pub const TMP_SUFFIX: &str = ".shale-move";

/// What an earlier run that did not end left behind.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Left {
    /// The notes and files that had reached their new place: (from, to), vault-relative.
    pub done: Vec<(PathBuf, PathBuf)>,
    /// Partial copies that were removed.
    pub removed: usize,
    /// The copies made for a moved note: (original, copy, the note that gets the copy).
    pub copies: Vec<(PathBuf, PathBuf, Option<PathBuf>)>,
    /// The files that go with the notes of `done`, whether they were reached or not.
    pub files: Vec<Retry>,
}

/// The open journal of a run.
pub struct Journal {
    path: PathBuf,
    file: Option<fs::File>,
}

fn journal_path(root: &Path) -> PathBuf {
    crate::device_local::local_dir(root).join(FILE)
}

/// Whether the vault at `root` has a journal: a run was interrupted (ADDON-023).
pub fn interrupted(root: &Path) -> bool {
    journal_path(root).is_file()
}

/// The pairs (from, to) of the journal of the vault at `root` whose move really happened, for a window that must follow a run that ended in
/// an error or a panic with files already at their new places (#1372). Read only: it removes no partial copy and writes nothing (that is
/// [`Journal::open`], at the next run). Decided by the disk, as the next run decides: a `move` or `done` line whose `to` is there and whose
/// `from` is gone; a `done` line with both there (a file that crossed a mount) only when the bytes are the same. A `copy` line is none (its
/// original stays for good). No journal is no pair; one that cannot be read is an error.
pub fn moved(root: &Path) -> io::Result<Vec<(PathBuf, PathBuf)>> {
    let text = match crate::fsutil::read_to_string(journal_path(root)) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let mut out: Vec<(PathBuf, PathBuf)> = Vec::new();
    for line in text.lines() {
        let (crossed, pair) = match (line.strip_prefix("move "), line.strip_prefix("done ")) {
            (Some(p), _) => (false, p),
            (_, Some(p)) => (true, p),
            _ => continue,
        };
        let Some((from, to)) = pair.split_once('\t') else { continue };
        let (from, to) = (PathBuf::from(from), PathBuf::from(to));
        let (to_there, from_there) = (root.join(&to).exists(), root.join(&from).exists());
        let same = || matches!((crate::fsutil::read(root.join(&from)), crate::fsutil::read(root.join(&to))), (Ok(a), Ok(b)) if a == b);
        if to_there && (!from_there || (crossed && same())) && !out.contains(&(from.clone(), to.clone())) {
            out.push((from, to));
        }
    }
    Ok(out)
}

impl Journal {
    /// Open the journal of the vault at `root` for a run. A journal an earlier run left is read: its partial copies
    /// are removed and its finished steps are returned, and the run appends to it; only [`Journal::finish`] removes it, so a crash during
    /// the repair is repaired again by the next start.
    pub fn open(root: &Path) -> io::Result<(Journal, Left)> {
        let path = journal_path(root);
        let mut left = Left::default();
        if path.exists() {
            // a journal that cannot be read stops the run and is kept as it is: what it names is never guessed (#1389)
            let text = crate::fsutil::read_to_string(&path).map_err(|e| io::Error::other(format!("the journal of an interrupted move cannot be read ({e}): it is kept and nothing is moved")))?;
            for line in text.lines() {
                if let Some(rel) = line.strip_prefix("tmp ") {
                    let abs = root.join(rel);
                    // only what this journal names and what is a partial copy by its name
                    if abs.to_string_lossy().ends_with(TMP_SUFFIX) && fs::remove_file(&abs).is_ok() {
                        left.removed += 1;
                    }
                } else if let Some(fields) = line.strip_prefix("copy ") {
                    let mut f = fields.split('\t');
                    if let (Some(from), Some(to)) = (f.next(), f.next()) {
                        left.copies.push((PathBuf::from(from), PathBuf::from(to), f.next().map(PathBuf::from)));
                    }
                } else if let Some(fields) = line.strip_prefix("file ") {
                    left.files.extend(Retry::parse(fields));
                } else if let Some(pair) = line.strip_prefix("done ") {
                    if let Some((from, to)) = pair.split_once('\t') {
                        left.done.push((PathBuf::from(from), PathBuf::from(to)));
                    }
                } else if let Some(pair) = line.strip_prefix("move ") {
                    // decided by the disk: `to` there and `from` gone is a move that happened; anything else is not one this journal can claim
                    if let Some((from, to)) = pair.split_once('\t') {
                        let (from, to) = (PathBuf::from(from), PathBuf::from(to));
                        if root.join(&to).exists() && !root.join(&from).exists() && !left.done.contains(&(from.clone(), to.clone())) {
                            left.done.push((from, to));
                        }
                    }
                }
            }
        }
        let done = &left.done;
        left.files.retain(|f| done.iter().any(|(_, to)| *to == f.note));
        // the old lines stay: a second crash before the repair is done finds them again, and the journal is removed only when the run ended (#1389)
        let file = crate::fsutil::open_private_log(&path, true)?;
        Ok((Journal { path, file: Some(file) }, left))
    }

    /// A journal whose lines cannot be written, as a full disk would leave it (a file opened for reading only): for the tests of ADDON-043.
    #[cfg(test)]
    pub fn unwritable(root: &Path) -> io::Result<Journal> {
        let (opened, _) = Journal::open(root)?;
        let path = opened.path.clone();
        drop(opened);
        Ok(Journal { file: Some(fs::File::open(&path)?), path })
    }

    fn line(&mut self, text: &str) -> io::Result<()> {
        let Some(f) = self.file.as_mut() else { return Ok(()) };
        // an empty line first: the line before may have been cut off by a crash or a full disk, and the record must not become its end
        f.write_all(format!("\n{text}\n").as_bytes())?;
        f.sync_data()
    }

    /// A copy is about to be written at `rel`.
    pub fn copying(&mut self, rel: &Path) -> io::Result<()> {
        self.line(&format!("tmp {}", crate::vault::rel_to_string(rel)))
    }

    /// The rename of `from` to `to` is about to be tried (`to` is a free name): written and synced first; an error means that nothing may be moved.
    pub fn moving(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.line(&format!("move {}\t{}", crate::vault::rel_to_string(from), crate::vault::rel_to_string(to)))
    }

    /// [`Journal::moving`] for a note with its files, which go to `files_dir` after it: one write, so the note never moves without a record of its files.
    pub fn moving_note(&mut self, from: &Path, to: &Path, files_dir: &Path, files: &[FileMove]) -> io::Result<()> {
        let rel = crate::vault::rel_to_string;
        let mut text: String = files.iter().map(|f| format!("file {}\n", Retry { note: to.into(), files_dir: files_dir.into(), from: f.from.clone(), copy: f.copy }.line())).collect();
        text.push_str(&format!("move {}\t{}", rel(from), rel(to)));
        self.line(&text)
    }

    /// `from` is at `to` now, or (for a file that crosses a mount) its checked copy is about to take the name `to`: written before that, so a
    /// crash finds the pair with both files there and removes the original once the links follow and the bytes are the same.
    pub fn done(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.line(&format!("done {}\t{}", crate::vault::rel_to_string(from), crate::vault::rel_to_string(to)))
    }

    /// `from` is being copied to `to` for the moved `note` and stays where it is (another note embeds it): written before the copy takes its name;
    /// resume makes the links of `note` follow the copy when it is there, and removes nothing.
    pub fn copied(&mut self, from: &Path, to: &Path, note: &Path) -> io::Result<()> {
        let rel = crate::vault::rel_to_string;
        self.line(&format!("copy {}\t{}\t{}", rel(from), rel(to), rel(note)))
    }

    /// The run ended (finished, or stopped by Cancel): nothing is left to resume.
    pub fn finish(mut self) {
        self.file = None;
        let _ = fs::remove_file(&self.path);
    }
}
