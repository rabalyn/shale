//! The folders of the diagram helper and the reading of what it leaves in them (EXT-343, EXT-345, EXT-359, EXT-360). One helper serves all open diagrams of an add-on, so its sandbox is
//! fixed when it starts: it may read `<run>/in` and read and write `<run>/out` (the confinement of an engine, [`Confinement::of`](crate::extension::engine::folder::Confinement)), and each open
//! diagram has a folder of its own below each: `in/<session>/` holds the one copy of the file and `out/<session>/` is where the helper writes the display lists and pictures of that session.
//! The host reads **only** from the output folder of the session that is asked about, only by a plain file name, never through a link, and never more bytes than the size the helper said and
//! the limit allow ([`read_output`]). Everything is removed with the session ([`Workspace::drop_session`]) and the whole run folder when the helper ends.

use crate::extension::engine::folder::RunDirs;
use crate::fsutil::FileLock;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The folder below the data folder that holds the run folders.
fn runs_dir(data_root: &Path) -> PathBuf {
    data_root.join("shale").join("diagrams")
}

/// The file of a run folder, next to `in` and `out` and out of the helper's reach, that its Shale process holds a lock on while it lives (the system gives the lock back when the
/// process ends, also by a crash). A run folder whose lock can be taken belongs to no living Shale and is removed ([`sweep`]).
const LOCK_FILE: &str = "lock";

/// The folders of one run of a helper, below the host's own data folder (never below the helper's own, which it may write to).
///
/// **The rule of this module: the host never deletes, writes or creates a file by a path below `out/`**, which the helper may write to and swap for a link at any moment. The one thing it removes there is
/// a whole session folder with [`fs::remove_dir_all`], which removes a link in the place of the folder **as a link, without following it**: the standard library says so for every system (`remove_dir_all`
/// "does not follow symbolic links and will simply remove the symbolic link itself"; on Unix it looks at the path first and unlinks a link, and walks a real folder relative to open descriptors; on Windows
/// it opens with `FILE_FLAG_OPEN_REPARSE_POINT`).
///
/// **Private:** the run folder, `in` and `out` are made owner-only (mode 0700; on Windows a protected access list for the user), so the copy of a person's file is not readable by others.
pub struct Workspace {
    dirs: RunDirs,
    /// The lock of the run folder; taken away (and released) before the folder is removed, which Windows needs.
    lock: Option<FileLock>,
}

impl Workspace {
    /// A new run folder with `in` and `out` below `data_root`. The name has the process id, the time and a count; the folder is made with `create_dir`, so a name that is taken is an error and
    /// never adopted, and it holds a lock file this process keeps locked.
    pub fn create(data_root: &Path) -> io::Result<Workspace> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let run = format!("d{}-{}-{}", std::process::id(), crate::time::now(), NEXT.fetch_add(1, Ordering::Relaxed));
        Workspace::create_named(data_root, &run)
    }

    pub(super) fn create_named(data_root: &Path, run: &str) -> io::Result<Workspace> {
        let parent = runs_dir(data_root);
        fs::create_dir_all(&parent).map_err(|e| io::Error::new(e.kind(), format!("{} could not be made ({e})", parent.display())))?;
        let dirs = RunDirs { base: parent.join(run) };
        crate::fsutil::create_private_dir_new(&dirs.base)?;
        let mut space = Workspace { dirs, lock: None };
        // (the lock comes first: a folder that has none holds no copy, and a sweep leaves it alone)
        space.lock = Some(crate::fsutil::try_lock_file(&space.dirs.base.join(LOCK_FILE))?.ok_or_else(|| io::Error::new(io::ErrorKind::AlreadyExists, "the run folder is locked by another process"))?);
        for dir in [space.dirs.input(), space.dirs.output()] {
            crate::fsutil::create_private_dir_new(&dir)?;
        }
        Ok(space)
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
    /// handed to the helper, and no path of the vault is told); the copy is owner-only. What a session left before is removed first, so a diagram that is opened again starts clean: **this
    /// removes the pictures of the pages read before**, so the pictures of a page have to be read when the page comes. Returns the two folders.
    pub fn put_session(&self, session: &str, name: &str, bytes: &[u8]) -> io::Result<(PathBuf, PathBuf)> {
        self.drop_session(session);
        let (input, output) = (self.session_in(session), self.session_out(session));
        for dir in [&input, &output] {
            fs::create_dir_all(dir).map_err(|e| io::Error::new(e.kind(), format!("{} could not be made ({e})", dir.display())))?;
        }
        crate::fsutil::create_new_private(&input.join(name), bytes)?;
        Ok((input, output))
    }

    /// Removes the copy and the output of `session`. A link in the place of the output folder is removed as a link; what it points to stays (see the rule above).
    pub fn drop_session(&self, session: &str) {
        for dir in [self.session_in(session), self.session_out(session)] {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        drop(self.lock.take());
        let _ = fs::remove_dir_all(&self.dirs.base);
    }
}

/// Removes the run folders of Shale processes that ended without removing them (a crash, a power cut), which hold copies of a person's files. A folder is removed only when it is a real folder
/// (a link is never followed and never removed here), has the lock file, and **the lock can be taken**, which means no living process holds it. A folder with no lock file holds no copy
/// (the lock is made before `in` and `out`) and stays; so does every folder whose lock is held, also by another Shale of the same user.
pub fn sweep(data_root: &Path) {
    let Ok(entries) = fs::read_dir(runs_dir(data_root)) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let real = |p: &Path, dir: bool| fs::symlink_metadata(p).is_ok_and(|m| !m.file_type().is_symlink() && if dir { m.is_dir() } else { m.is_file() });
        let lock_path = path.join(LOCK_FILE);
        if !real(&path, true) || !real(&lock_path, false) {
            continue;
        }
        if let Ok(Some(lock)) = crate::fsutil::try_lock_file(&lock_path) {
            drop(lock);
            let _ = fs::remove_dir_all(&path);
        }
    }
}

/// A file name the helper may name: one part, not empty, at most 128 characters, no separator or drive, no control character, not `.` or `..`, and no trailing dot or blank (Windows).
pub fn is_plain_name(name: &str) -> bool {
    let bad = name.is_empty() || name.chars().count() > 128 || name == "." || name == ".." || name.contains(['/', '\\', ':']) || name.chars().any(char::is_control) || name.ends_with(['.', ' ']);
    !bad
}

/// The words for a file that could not be opened: what the folder and the file are, looked at after the open failed (the look only explains, it decides nothing).
fn why_not_opened(dir: &Path, name: &str, e: &std::io::Error) -> String {
    let Ok(folder) = fs::symlink_metadata(dir) else { return "the folder of the diagram is gone".to_string() };
    if folder.file_type().is_symlink() || !folder.is_dir() {
        return "the folder of the diagram is a link or not a folder".to_string();
    }
    match fs::symlink_metadata(dir.join(name)) {
        Err(_) => format!("the add-on left no file {name}"),
        // (Windows does not open a folder at all, where the other systems open it and ask the open file: the same words either way)
        Ok(m) if !m.is_file() => format!("{name} is a link or not a file"),
        Ok(_) => format!("{name} could not be opened ({e})"),
    }
}

/// The file `name` of the output folder `dir` of one session, which the helper said is `declared` bytes (EXT-345, EXT-360). It is refused, with the reason in words, unless the name is plain
/// ([`is_plain_name`]), the file is opened **without a link followed** (on Unix the folder is opened first and the file relative to it, so neither can be swapped for a link between a look and
/// the open, and a FIFO in the place does not block: `fsutil::open_in_folder_no_follow`), the open file is a regular file (asked of the descriptor, not of the path), its size is the declared one and at most
/// `max`. The size is looked at **before** the file is read and the read itself stops one byte past the declared size, so a file that grows while it is read, or that lies about its size, is
/// not read whole either. **What stays open off Unix:** a link put in place between the look at the path and the open is not caught there.
pub fn read_output(dir: &Path, name: &str, declared: u64, max: u64) -> Result<Vec<u8>, String> {
    if !is_plain_name(name) {
        return Err(format!("the file name {name:?} is not a plain name inside the folder of the diagram"));
    }
    if declared > max {
        return Err(format!("the add-on said the file is {declared} bytes and the limit is {max}"));
    }
    let file = crate::fsutil::open_in_folder_no_follow(dir, name).map_err(|e| why_not_opened(dir, name, &e))?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err(format!("{name} is a link or not a file"));
    }
    if meta.len() != declared {
        return Err(format!("{name} is {} bytes and the add-on said {declared}", meta.len()));
    }
    let mut bytes = Vec::new();
    file.take(declared + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 != declared {
        return Err(format!("{name} changed while it was read"));
    }
    Ok(bytes)
}
