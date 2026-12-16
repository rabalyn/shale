//! The folders of the diagram helper and the reading of what it leaves in them (EXT-343, EXT-345, EXT-359, EXT-360). One helper serves all open diagrams of an add-on, so its sandbox is
//! fixed when it starts: it may read `<run>/in` and read and write `<run>/out` (the confinement of an engine, [`Confinement::of`](crate::extension::engine::folder::Confinement)), and each open
//! diagram has a folder of its own below each: `in/<session>/` holds the one copy of the file and `out/<session>/` is where the helper writes the display lists and pictures of that session.
//! The host reads **only** from the output folder of the session that is asked about, only by a plain file name, never through a link, and never more bytes than the size the helper said and
//! the limit allow ([`read_output`]). Everything is removed with the session ([`Workspace::drop_session`]) and the whole run folder when the helper ends.

use crate::extension::engine::folder::RunDirs;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The folders of one run of a helper, below the host's own data folder (never below the helper's own, which it may write to).
pub struct Workspace {
    dirs: RunDirs,
}

impl Workspace {
    /// A new, empty run folder with `in` and `out` below `data_root`, named by a run id that is not used twice.
    pub fn create(data_root: &Path) -> io::Result<Workspace> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let run = format!("d{}-{}", crate::time::now(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dirs = RunDirs { base: data_root.join("shale").join("diagrams").join(run) };
        for dir in [dirs.input(), dirs.output()] {
            fs::create_dir_all(&dir).map_err(|e| io::Error::new(e.kind(), format!("{} could not be made ({e})", dir.display())))?;
        }
        Ok(Workspace { dirs })
    }

    /// The folders the helper's sandbox is made of.
    pub fn dirs(&self) -> &RunDirs {
        &self.dirs
    }

    /// The read-only folder of one session: it holds the copy of the file.
    pub fn session_in(&self, session: &str) -> PathBuf {
        self.dirs.input().join(session)
    }

    /// The folder of one session that the helper writes to.
    pub fn session_out(&self, session: &str) -> PathBuf {
        self.dirs.output().join(session)
    }

    /// Makes the folders of `session` and puts `bytes` into the input folder as `name`, the bytes of the file exactly as the host read them (the file of the vault is never
    /// handed to the helper, and no path of the vault is told). What a session left before is removed first, so a diagram that is opened again starts clean. Returns the two folders.
    pub fn put_session(&self, session: &str, name: &str, bytes: &[u8]) -> io::Result<(PathBuf, PathBuf)> {
        self.drop_session(session);
        let (input, output) = (self.session_in(session), self.session_out(session));
        for dir in [&input, &output] {
            fs::create_dir_all(dir).map_err(|e| io::Error::new(e.kind(), format!("{} could not be made ({e})", dir.display())))?;
        }
        crate::fsutil::create_new_scratch(&input.join(name), bytes)?;
        Ok((input, output))
    }

    /// Removes the copy and the output of `session`.
    pub fn drop_session(&self, session: &str) {
        for dir in [self.session_in(session), self.session_out(session)] {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dirs.base);
    }
}

/// A file name the helper may name: one part, not empty, at most 128 characters, no separator or drive, no control character, not `.` or `..`, and no trailing dot or blank (Windows).
pub fn is_plain_name(name: &str) -> bool {
    let bad = name.is_empty() || name.chars().count() > 128 || name == "." || name == ".." || name.contains(['/', '\\', ':']) || name.chars().any(char::is_control) || name.ends_with(['.', ' ']);
    !bad
}

/// Whether both say they are the same file on disk (the inode and the device on Unix; elsewhere the size, which the caller has checked as well).
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        a.dev() == b.dev() && a.ino() == b.ino()
    }
    #[cfg(not(unix))]
    {
        a.len() == b.len()
    }
}

/// The file `name` of the output folder `dir` of one session, which the helper said is `declared` bytes (EXT-345, EXT-360). It is refused, with the reason in words, unless the name is plain
/// ([`is_plain_name`]), `dir` is a real folder and not a link, the file is a regular file and not a link, its size is the declared one and at most `max`, and it is still that file
/// when it is opened (a link put in its place meanwhile is refused). The size is looked at **before** the file is read and the read itself stops one byte past the declared size, so a file
/// that grows while it is read, or that lies about its size, is not read whole either.
pub fn read_output(dir: &Path, name: &str, declared: u64, max: u64) -> Result<Vec<u8>, String> {
    if !is_plain_name(name) {
        return Err(format!("the file name {name:?} is not a plain name inside the folder of the diagram"));
    }
    if declared > max {
        return Err(format!("the add-on said the file is {declared} bytes and the limit is {max}"));
    }
    let folder = fs::symlink_metadata(dir).map_err(|_| "the folder of the diagram is gone".to_string())?;
    if folder.file_type().is_symlink() || !folder.is_dir() {
        return Err("the folder of the diagram is a link or not a folder".to_string());
    }
    let path = dir.join(name);
    let before = fs::symlink_metadata(&path).map_err(|_| format!("the add-on left no file {name}"))?;
    if before.file_type().is_symlink() || !before.is_file() {
        return Err(format!("{name} is a link or not a file"));
    }
    if before.len() != declared {
        return Err(format!("{name} is {} bytes and the add-on said {declared}", before.len()));
    }
    let file = crate::fsutil::open_read(&path).map_err(|e| e.to_string())?;
    if !file.metadata().is_ok_and(|opened| opened.is_file() && opened.len() == declared && same_file(&before, &opened)) {
        return Err(format!("{name} changed while it was opened"));
    }
    let mut bytes = Vec::new();
    file.take(declared + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 != declared {
        return Err(format!("{name} changed while it was read"));
    }
    Ok(bytes)
}
