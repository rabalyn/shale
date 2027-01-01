//! The files that could not be moved, for the next start and Move now (ADDON-022): a small list in the vault's
//! device-local state ([`crate::device_local::local_dir`]), one line each, `note<TAB>files folder<TAB>file<TAB>copy`.
//! A note that could not be moved is not in it: the plan finds it again by itself. A file whose note did move is,
//! because the note is below the addons folder now and the plan does not look there.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The file in the device-local folder.
pub const FILE: &str = "addons-move.left";

/// One file to try again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Retry {
    /// The note it belongs to, where the note is now (vault-relative).
    pub note: PathBuf,
    /// The folder its files go to (vault-relative).
    pub files_dir: PathBuf,
    /// The file where it is (vault-relative).
    pub from: PathBuf,
    /// It is copied, not moved, because another note embeds it as well.
    pub copy: bool,
}

impl Retry {
    /// The entry as one line, without its end.
    pub(super) fn line(&self) -> String {
        let rel = crate::vault::rel_to_string;
        format!("{}\t{}\t{}\t{}", rel(&self.note), rel(&self.files_dir), rel(&self.from), if self.copy { "copy" } else { "move" })
    }

    /// The entry a line holds; none when a field is missing.
    pub(super) fn parse(line: &str) -> Option<Retry> {
        let mut p = line.split('\t');
        let (note, files_dir, from, copy) = (p.next()?, p.next()?, p.next()?, p.next()?);
        Some(Retry { note: PathBuf::from(note), files_dir: PathBuf::from(files_dir), from: PathBuf::from(from), copy: copy == "copy" })
    }
}

fn path(root: &Path) -> PathBuf {
    crate::device_local::local_dir(root).join(FILE)
}

/// The files the last run left, in the order they were written.
pub fn read(root: &Path) -> Vec<Retry> {
    let Ok(text) = crate::fsutil::read_to_string(path(root)) else { return vec![] };
    text.lines().filter_map(Retry::parse).collect()
}

/// Keep `left` for the next run; an empty list takes the file away.
pub fn write(root: &Path, left: &[Retry]) -> io::Result<()> {
    let file = path(root);
    if left.is_empty() {
        return match fs::remove_file(&file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let text: String = left.iter().map(|r| r.line() + "\n").collect();
    if let Some(dir) = file.parent() {
        crate::device_local::write_path(root, dir)?;
        crate::fsutil::make_dirs_for(root, dir)?;
    }
    crate::device_local::write_path(root, &file)?;
    crate::fsutil::write_atomic(&file, text.as_bytes())
}
