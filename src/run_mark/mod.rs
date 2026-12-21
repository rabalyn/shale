//! The mark of a run: how Shale finds out that the last run did not end properly (CRASH-009, CRASH-010, #1451).
//!
//! Only the normal window that holds the lock of the single instance (`instance::is_owner`, `crash::takes_part`) writes and reads the mark: a second Shale, a command and a
//! run of the testing aids leave it alone. At the start of the window [`start`] reads the old mark **before** it writes the new one; an old mark of the same run of the
//! computer ([`boot`]) that no crash report explains is an end that was not proper: the notice is written to a file of its own first (so a second run that dies too does not
//! lose it) and shown until the person closes it ([`notice`], [`dismiss_notice`]). The new mark is written after that. The mark is removed at every way out that is no
//! crash ([`end`], [`settle`]); what is left is a crash that no report explains (a kill, the memory of the computer, a fault of a driver or a library, an abort).
//!
//! The mark holds the version, the start of the run and the start of the computer, in the data folder, for the user only, never in a vault (one JSON file of fewer than
//! 1 KiB). A mark that cannot be written is told on stderr and nothing else happens. A mark that is damaged, too big or of a newer format is removed without a notice.

pub mod boot;
#[cfg(test)]
mod tests;

use crate::fsutil;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// The version of the format of the mark and of the notice.
const FORMAT: u64 = 1;
/// The most bytes of the file that are read.
const MAX_BYTES: usize = 1024;
/// The most characters of a text field.
const MAX_FIELD: usize = 64;
const MARK_FILE: &str = "run-mark.json";
const NOTICE_FILE: &str = "run-notice.json";

/// What a run leaves: it is also what the notice keeps of the run that did not end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub format: u64,
    pub version: String,
    /// when the run started, seconds since 1970 (`instance::run_started`, the `started` of a crash report)
    pub started: u64,
    /// the start of the computer ([`boot::current`])
    pub boot: String,
}

/// What a file holds.
#[derive(Debug, PartialEq, Eq)]
pub enum Read {
    Missing,
    /// damaged, too big, not a file or of a newer format: no notice
    Unusable,
    Mark(Mark),
}

/// What the old mark says.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// nothing is said: the computer was restarted since, or that cannot be told
    Silent,
    /// a crash report of the same run explains it: the crash window or its notice has it
    Explained,
    /// the run did not end properly and nothing explains it
    DidNotEnd,
}

/// The data folder `shale` of the person: where the mark and the notice are.
pub fn dir() -> PathBuf {
    crate::instance::default_dir()
}

/// Read the file at `path` as a mark: a file that is not there, one that cannot be used, or the mark.
pub fn read(path: &Path) -> Read {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Read::Missing,
        Ok(meta) if meta.file_type().is_file() => {}
        _ => return Read::Unusable,
    }
    let Some(text) = fsutil::read_small_to_string(path, MAX_BYTES) else { return Read::Unusable };
    match serde_json::from_str::<Mark>(&text) {
        Ok(mark) if mark.format == FORMAT && mark.version.chars().count() <= MAX_FIELD && mark.boot.chars().count() <= MAX_FIELD => Read::Mark(mark),
        _ => Read::Unusable,
    }
}

/// What an old mark `old` says of the run before, for a run of the computer whose start is `boot_now`: `reports` are the starts of the runs that have a crash report.
/// A mark of another run of the computer, or one that cannot be compared, is silent (owner decision of 2026-12-16).
pub fn verdict(old: &Mark, boot_now: &str, reports: &[u64]) -> Verdict {
    match boot::same(&old.boot, boot_now, boot::TOLERANCE_SECS) {
        Some(true) if reports.contains(&old.started) => Verdict::Explained,
        Some(true) => Verdict::DidNotEnd,
        _ => Verdict::Silent,
    }
}

/// The mark of one run, as a value: it holds what was written, and [`settle`](RunMark::settle) takes the file away, [`restore`](RunMark::restore) puts it back and
/// [`end`](RunMark::end) ends it. The process has one, in a static (the functions of this module act on it); a test makes one of its own and a folder of its own, so
/// that nothing that runs in the same process (a close of another test's window calls [`end`]) can touch it.
#[derive(Default)]
pub struct RunMark {
    held: Option<Held>,
}

/// What a mark is: where it is, what it holds and whether the file is there.
struct Held {
    path: PathBuf,
    #[cfg(any(windows, test))]
    bytes: Vec<u8>,
    on_disk: bool,
}

/// The mark of this process.
static PROCESS: Mutex<RunMark> = Mutex::new(RunMark { held: None });

fn process() -> std::sync::MutexGuard<'static, RunMark> {
    PROCESS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Take the mark file away. A file that is not there is fine; any other failure is told, because the next start would say that this run did not end properly.
fn remove(path: &Path) {
    if let Err(e) = std::fs::remove_file(path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            eprintln!("shale: the mark of this run could not be removed ({e}); the next start will say that it did not end properly");
        }
    }
}

impl RunMark {
    /// The start of a run in the folder `folder`: read the old mark, say what it says, write the new one ([`start_with`]). The new mark is held.
    pub fn start(&mut self, folder: &Path, boot_now: &str, started: u64, version: &str, reports: &[u64]) -> Result<(), String> {
        self.start_with(folder, boot_now, started, version, reports, fsutil::write_atomic_private)
    }

    /// [`start`](RunMark::start) with the way the new mark is written named (a test makes it fail).
    pub fn start_with(&mut self, folder: &Path, boot_now: &str, started: u64, version: &str, reports: &[u64], write: impl FnOnce(&Path, &[u8]) -> std::io::Result<()>) -> Result<(), String> {
        self.held = Some(start_in(folder, boot_now, started, version, reports, write)?);
        Ok(())
    }

    /// This run ends in good order (the window was closed and everything is saved, the restart after an update, a window that could not open and said why): the mark goes.
    pub fn end(&mut self) {
        if let Some(held) = self.held.take() {
            remove(&held.path);
        }
    }

    /// The system ends the session: a logout or a shutdown is never a crash, and the system may end this process while it saves, so the mark goes the moment the end
    /// is heard. [`restore`](RunMark::restore) puts it back when the end is cancelled.
    pub fn settle(&mut self) {
        if let Some(held) = self.held.as_mut().filter(|h| h.on_disk) {
            remove(&held.path);
            held.on_disk = false;
        }
    }

    /// The end of the session was cancelled and the program goes on: the mark is written again, as it was.
    #[cfg(any(windows, test))]
    pub fn restore(&mut self) {
        if let Some(held) = self.held.as_mut().filter(|h| !h.on_disk) {
            if fsutil::write_atomic_private(&held.path, &held.bytes).is_ok() {
                held.on_disk = true;
            }
        }
    }

    /// Is the file of the mark there, as far as this value knows?
    #[cfg(test)]
    pub fn on_disk(&self) -> bool {
        self.held.as_ref().is_some_and(|h| h.on_disk)
    }
}

/// The start of a run in the folder `folder`: read the old mark, say what it says (the notice file is written **before** the new mark, so a run that dies too does not
/// lose it), and write the new mark with `write`. When the new mark cannot be written the old one is removed too: its verdict is used, and it would be read again, and
/// the same end said again after the person closed the notice. The error is why the new mark could not be written.
fn start_in(folder: &Path, boot_now: &str, started: u64, version: &str, reports: &[u64], write: impl FnOnce(&Path, &[u8]) -> std::io::Result<()>) -> Result<Held, String> {
    let (mark_path, notice_path) = (folder.join(MARK_FILE), folder.join(NOTICE_FILE));
    match read(&mark_path) {
        Read::Missing => {}
        Read::Unusable => {
            let _ = std::fs::remove_file(&mark_path);
        }
        Read::Mark(old) => {
            if verdict(&old, boot_now, reports) == Verdict::DidNotEnd {
                // a notice that is there already is the first one: one is enough
                if let Err(e) = write_new(&notice_path, &old) {
                    eprintln!("shale: the notice that Shale did not end properly could not be kept ({e})");
                }
            }
        }
    }
    let new = Mark { format: FORMAT, version: version.chars().take(MAX_FIELD).collect(), started, boot: boot_now.chars().take(MAX_FIELD).collect() };
    let written = serde_json::to_vec(&new).map_err(|e| e.to_string()).and_then(|bytes| {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        write(&mark_path, &bytes).map_err(|e| e.to_string())?;
        Ok(bytes)
    });
    match written {
        Ok(bytes) => {
            #[cfg(not(any(windows, test)))]
            drop(bytes);
            Ok(Held {
                path: mark_path,
                #[cfg(any(windows, test))]
                bytes,
                on_disk: true,
            })
        }
        Err(e) => {
            let _ = std::fs::remove_file(&mark_path);
            Err(e)
        }
    }
}

/// A file that is not there yet, for the user only: the notice of the run that did not end. An existing one stays.
fn write_new(path: &Path, old: &Mark) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(old).map_err(std::io::Error::other)?;
    match fsutil::create_new_private(path, &bytes) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        other => other,
    }
}

/// The start of a run in `folder` for **this process**: [`RunMark::start`] on the mark that the functions below act on.
pub fn start_at(folder: &Path, boot_now: &str, started: u64, version: &str, reports: &[u64]) -> Result<(), String> {
    process().start(folder, boot_now, started, version, reports)
}

/// The start of the window: `main` calls it for the normal window that holds the lock of the single instance. A mark that cannot be written is told on stderr only.
pub fn start() {
    let reports = crate::crash_report::started_times(&crate::crash_report::default_dir());
    match start_at(&dir(), &boot::current(), crate::instance::run_started(), env!("CARGO_PKG_VERSION"), &reports) {
        // the system asked the program to end before the mark was there: that end is no crash either (`State::request` sets its flag first and settles after it, so
        // either that call finds the mark held, or this one finds the flag)
        Ok(()) if crate::session_end::process().requested() => settle(),
        Ok(()) => {}
        Err(e) => eprintln!("shale: the mark of this run could not be written ({e})"),
    }
}

/// Does this start write the mark? Only the normal window (`crash::takes_part`) that holds the lock of the single instance: not a second Shale, not a command, not a
/// run of the testing aids.
pub fn writes(normal_window: bool, owner: bool) -> bool {
    normal_window && owner
}

/// The mark of this process ends in good order ([`RunMark::end`]).
pub fn end() {
    process().end();
}

/// The system ended the session ([`RunMark::settle`]).
pub fn settle() {
    process().settle();
}

/// The end of the session was cancelled ([`RunMark::restore`]).
#[cfg(windows)]
pub fn restore() {
    process().restore();
}

/// The notice that the last run did not end properly, until the person closes it: the run it is about. `None` when there is none, or the file cannot be used (it is
/// removed then).
pub fn notice(folder: &Path) -> Option<Mark> {
    let path = folder.join(NOTICE_FILE);
    match read(&path) {
        Read::Mark(mark) => Some(mark),
        Read::Unusable => {
            let _ = std::fs::remove_file(&path);
            None
        }
        Read::Missing => None,
    }
}

/// The person closed the notice.
pub fn dismiss_notice(folder: &Path) {
    let _ = std::fs::remove_file(folder.join(NOTICE_FILE));
}
