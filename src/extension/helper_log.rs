//! The helper's stderr in a log file (#1360, EXT-286). A helper's stderr was thrown away, so a helper that failed left no trace. The host
//! now reads the pipe on a thread of its own, scrubs each line (`shale_source_protocol::scrub`: no token, no password, no query of a URL) and
//! writes it to `<data>/shale/addons/<id>/helper.log` (the folder of EXT-022). The **host** writes the file, never the confined helper (its sandbox
//! may give it no way to write there), and the file is capped: at [`FILE_CAP`] bytes it becomes `helper.log.1` (the older one is dropped), so
//! the two files together are never more than twice the cap (1 MiB). The log keeps the lines of earlier starts of the helper, newest last.

use shale_source_protocol::scrub::scrub;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

/// The name of the log in the add-on's data folder.
pub const FILE_NAME: &str = "helper.log";

/// The size at which the log is moved to `helper.log.1` and a new one is begun.
pub const FILE_CAP: u64 = 512 * 1024;

/// The longest line that is kept whole: a longer one is cut into pieces of this size (the reader never holds more).
const MAX_LINE: u64 = 64 * 1024;

/// The log file of the helper whose data folder is `dir`.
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
}

impl Log {
    /// A log at `path`; the file is opened (appended to) by the first line, so a silent helper leaves none.
    pub fn new(path: PathBuf) -> Log {
        Log { path, file: None, size: 0 }
    }

    fn open(&mut self) -> Option<&mut File> {
        if self.file.is_none() {
            let mut options = OpenOptions::new();
            options.create(true).append(true);
            // the lines are the helper's own words: for the person only
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let file = options.open(&self.path).ok()?;
            self.size = file.metadata().map_or(0, |m| m.len());
            self.file = Some(file);
        }
        self.file.as_mut()
    }

    /// One line (its line break is not needed), scrubbed.
    pub fn line(&mut self, text: &str) {
        let entry = format!("{}\n", scrub(text.trim_end_matches(['\n', '\r'])));
        let len = entry.len() as u64;
        if self.open().is_none() {
            return;
        }
        if self.size > 0 && self.size + len > FILE_CAP {
            self.file = None;
            let old = rotated(&self.path);
            // (a rename onto an existing file fails on Windows)
            let _ = std::fs::remove_file(&old);
            let _ = std::fs::rename(&self.path, &old);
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

/// Starts the thread that keeps the helper's stderr in `<dir>/helper.log`. A pipe that nobody reads would stop the helper when it is full, so
/// when the thread cannot start the pipe is dropped (the helper's writes then fail, which it survives).
pub fn keep(stderr: impl Read + Send + 'static, dir: &Path, id: &str) {
    let log = Log::new(path_in(dir));
    if let Err(e) = std::thread::Builder::new().name(format!("extension-stderr-{id}")).spawn(move || pump(stderr, log)) {
        tracing::warn!(extension = %id, "the helper's stderr is not kept: {e}");
    }
}
