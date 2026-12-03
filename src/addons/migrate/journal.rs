//! The journal of the move (ADDON-022, ADR-0058 §5.4, ADR-0003): a file in the vault's device-local
//! state ([`crate::device_local::local_dir`], so it is not part of the vault and never synced, ADR-0005) that says
//! what the running move has done, so that the next start can resume it before any sync runs.
//!
//! One line per step, appended before the step has an effect that a crash could leave half done:
//!
//! ```text
//! tmp <vault path>          a copy is being written there; a crash leaves a partial file
//! done <from> <to>          one note or file reached its new place (a file that crossed a mount: its copy is whole, the original may remain)
//! copy <from> <to>          a file another note embeds was copied; its original stays for good
//! ```
//!
//! A step of the move is either a rename that never replaces (atomic) or a copy that is checked
//! before it takes its name, so the original is never removed before its copy is whole. What a
//! crash can leave is a partial copy (`tmp`), which the next start removes, and a note whose links
//! were not all rewritten yet, which the next start repairs ([`Journal::open`] tells the pairs).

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

impl Journal {
    /// Open the journal of the vault at `root` for a run. A journal an earlier run left is read: its partial copies
    /// are removed and its finished steps are returned, and the journal starts again.
    pub fn open(root: &Path) -> io::Result<(Journal, Left)> {
        let path = journal_path(root);
        let mut left = Left::default();
        if let Ok(text) = crate::fsutil::read_to_string(&path) {
            for line in text.lines() {
                if let Some(rel) = line.strip_prefix("tmp ") {
                    let abs = root.join(rel);
                    // only what this journal names and what is a partial copy by its name
                    if abs.to_string_lossy().ends_with(TMP_SUFFIX) && fs::remove_file(&abs).is_ok() {
                        left.removed += 1;
                    }
                } else if let Some(pair) = line.strip_prefix("done ") {
                    if let Some((from, to)) = pair.split_once('\t') {
                        left.done.push((PathBuf::from(from), PathBuf::from(to)));
                    }
                }
            }
        }
        let file = crate::fsutil::open_private_log(&path, false)?;
        Ok((Journal { path, file: Some(file) }, left))
    }

    fn line(&mut self, text: &str) -> io::Result<()> {
        let Some(f) = self.file.as_mut() else { return Ok(()) };
        writeln!(f, "{text}")?;
        f.sync_data()
    }

    /// A copy is about to be written at `rel`.
    pub fn copying(&mut self, rel: &Path) -> io::Result<()> {
        self.line(&format!("tmp {}", crate::vault::rel_to_string(rel)))
    }

    /// `from` is at `to` now.
    pub fn done(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.line(&format!("done {}\t{}", crate::vault::rel_to_string(from), crate::vault::rel_to_string(to)))
    }

    /// `from` was copied to `to` and stays where it is (another note embeds it): resume has nothing to move or remove.
    pub fn copied(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.line(&format!("copy {}\t{}", crate::vault::rel_to_string(from), crate::vault::rel_to_string(to)))
    }

    /// The run ended (finished, or stopped by Cancel): nothing is left to resume.
    pub fn finish(mut self) {
        self.file = None;
        let _ = fs::remove_file(&self.path);
    }
}
