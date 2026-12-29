//! The helper's stderr in a log file (#1360, EXT-286). A helper's stderr was thrown away, so a helper that failed left no trace. The host
//! now reads the pipe on a thread of its own, scrubs each line (`shale_source_protocol::scrub`: no token, no password, no query of a URL) and
//! writes it to `<data>/shale/addon-logs/<id>/helper.log`. That folder is **not** the add-on's data folder of EXT-022: a helper may write its data
//! folder, and a helper that could write where the unconfined host appends could put a link at the log and make the host write helper-chosen
//! text into any file of the person. No policy of a helper names the log folder, so the helper can neither read nor change it. The **host** writes
//! the file, never the helper, and never through a link: a link (or anything but a plain file) at the log, or a link as its folder, is refused, and
//! on Unix the file is opened with `O_NOFOLLOW` too. The file is capped: at [`FILE_CAP`] bytes it becomes `helper.log.1` (the older one is
//! replaced), so the two files together are never more than twice the cap (1 MiB); when that move fails the log stops for this run instead of
//! growing past the cap. The log keeps the lines of earlier starts of the helper, newest last. A `helper.log` that an earlier build left in the
//! add-on's data folder is never read, moved or followed.

use shale_source_protocol::scrub::scrub;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

/// The folder of the logs below `<data>/shale`, apart from the add-ons' data folders (`addons`) and their programs (`addon-programs`).
pub const DIR_NAME: &str = "addon-logs";

/// The name of the log in the add-on's log folder.
pub const FILE_NAME: &str = "helper.log";

/// The size at which the log is moved to `helper.log.1` and a new one is begun.
pub const FILE_CAP: u64 = 512 * 1024;

/// The longest line that is kept whole: a longer one is cut into pieces of this size (the reader never holds more).
const MAX_LINE: u64 = 64 * 1024;

/// `<data>/shale/addon-logs/<id>/`: the log folder of add-on `id`, which no helper policy names (EXT-286). Only an id that
/// `ProcessLauncher::new` accepts (`a-z`, `0-9`, `-`, `_`) may be given.
pub fn log_dir(data_root: &Path, id: &str) -> PathBuf {
    data_root.join("shale").join(DIR_NAME).join(id)
}

/// The log file in the log folder `dir`.
pub fn path_in(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

/// The older log: `helper.log.1`.
pub fn rotated(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".1");
    PathBuf::from(name)
}

/// A capped log file. Writing is best effort: a file that cannot be opened or written loses its lines, and the helper goes on.
pub struct Log {
    path: PathBuf,
    file: Option<File>,
    size: u64,
    /// The log is given up for this run (it was refused, or the cap could not be kept): the lines are read and dropped.
    stopped: bool,
}

/// Opens `path` for appending, never through a link: its folder and it must not be a link, it must be a plain file or not there yet.
fn open_plain(path: &Path) -> io::Result<File> {
    let refuse = |what: &str| io::Error::new(io::ErrorKind::PermissionDenied, format!("{} is {what}: the log is not written", path.display()));
    if let Some(folder) = path.parent() {
        let m = std::fs::symlink_metadata(folder)?;
        if crate::fsutil::is_link(&m) || !m.is_dir() {
            return Err(refuse("in a folder that is a link or no folder"));
        }
    }
    match std::fs::symlink_metadata(path) {
        Ok(m) if crate::fsutil::is_link(&m) || !m.is_file() => return Err(refuse("a link or no plain file")),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    // the lines are the helper's own words: for the person only; a link that appears after the checks above is refused by the open itself
    // (`O_NOFOLLOW` on Unix, a check of the link on every system)
    let file = crate::fsutil::open_private_log(path, true)?;
    let m = file.metadata()?;
    if !m.is_file() || crate::fsutil::is_link(&m) {
        return Err(refuse("a link or no plain file"));
    }
    Ok(file)
}

impl Log {
    /// A log at `path`; the file is opened (appended to) by the first line, so a silent helper leaves none.
    pub fn new(path: PathBuf) -> Log {
        Log { path, file: None, size: 0, stopped: false }
    }

    fn open(&mut self) -> Option<&mut File> {
        if self.file.is_none() {
            match open_plain(&self.path) {
                Ok(file) => {
                    self.size = file.metadata().map_or(0, |m| m.len());
                    self.file = Some(file);
                }
                Err(_) => {
                    self.stopped = true;
                    return None;
                }
            }
        }
        self.file.as_mut()
    }

    /// One line (its line break is not needed), scrubbed.
    pub fn line(&mut self, text: &str) {
        if self.stopped {
            return;
        }
        let entry = format!("{}\n", scrub(text.trim_end_matches(['\n', '\r'])));
        let len = entry.len() as u64;
        if self.open().is_none() {
            return;
        }
        if self.size > 0 && self.size + len > FILE_CAP {
            self.file = None;
            // a rename replaces the older log (also on Windows, where `rename_replace` tries again for a moment); when it fails the cap
            // cannot be kept by moving, so nothing more is written in this run
            if crate::fsutil::rename_replace(&self.path, &rotated(&self.path)).is_err() {
                self.stopped = true;
                return;
            }
            if self.open().is_none() {
                return;
            }
        }
        if let Some(file) = self.file.as_mut() {
            if file.write_all(entry.as_bytes()).is_ok() {
                self.size += len;
            }
        }
    }
}

/// Reads `stderr` to its end and writes it to `log`, line by line. Ends when the helper (and what it started) closes the pipe.
pub fn pump(stderr: impl Read, mut log: Log) {
    let mut reader = BufReader::new(stderr);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.by_ref().take(MAX_LINE).read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => log.line(&String::from_utf8_lossy(&buf)),
        }
    }
}

/// Starts the thread that keeps the helper's stderr in `<data_root>/shale/addon-logs/<id>/helper.log`. A pipe that nobody reads would stop
/// the helper when it is full, so the pipe is always read to its end; when the log folder cannot be made, or the thread cannot start, the lines are
/// lost (and when the thread cannot start the pipe is dropped: the helper's writes then fail, which it survives).
pub fn keep(stderr: impl Read + Send + 'static, data_root: &Path, id: &str) {
    let dir = log_dir(data_root, id);
    if let Err(e) = crate::fsutil::ensure_private_dir(&dir) {
        // the log then refuses itself (its folder is missing or no plain folder) and the thread only drains the pipe
        tracing::warn!(extension = %id, "the folder of the helper's log could not be made: {e}");
    }
    let log = Log::new(path_in(&dir));
    if let Err(e) = std::thread::Builder::new().name(format!("extension-stderr-{id}")).spawn(move || pump(stderr, log)) {
        tracing::warn!(extension = %id, "the helper's stderr is not kept: {e}");
    }
}
