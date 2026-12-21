//! The folder of crash reports and the copies of tab lists (CRASH-003, CRASH-005, CRASH-006, CRASH-008): where they are, how they are written, which are kept,
//! and how a report file is read as input. A report is a file `crash-<time>-<n>.txt` in `<data folder>/shale/crashes/`; the mark `crash-<time>-<n>.unseen` beside it
//! says that the crash window could not show it, so the next normal start does (CRASH-006).

use super::{Report, Times, JOB_KEEP, KEEP, MAX_FILE_BYTES};
use crate::fsutil;
use std::io;
use std::path::{Path, PathBuf};

const PREFIX: &str = "crash-";
/// The files of the reports of failed jobs (CRASH-012). A reader that knows only `crash-` files never sees them, and they are pruned apart from the reports of crashes.
const JOB_PREFIX: &str = "job-";
const EXT: &str = ".txt";
const MARK_EXT: &str = "unseen";

/// `<data folder>/shale/crashes` (CRASH-003).
pub fn default_dir() -> PathBuf {
    crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("crashes")
}

/// `<data folder>/shale/tab-copies`: the lists of open tabs that "Start without the open tabs" put aside (CRASH-008). Not a cache: nothing clears it.
pub fn tab_copies_dir() -> PathBuf {
    crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("tab-copies")
}

fn report_name(crashed: u64, n: u32) -> String {
    format!("{PREFIX}{crashed:012}-{n}{EXT}")
}

/// The time in the name of a report file; none when the name is no report's.
fn crashed_in(name: &str) -> Option<u64> {
    time_in(name, PREFIX)
}

/// The time in the name of a file of the report of a failed job; none when the name is none of those.
fn job_time_in(name: &str) -> Option<u64> {
    time_in(name, JOB_PREFIX)
}

fn time_in(name: &str, prefix: &str) -> Option<u64> {
    let (secs, n) = name.strip_prefix(prefix)?.strip_suffix(EXT)?.split_once('-')?;
    n.parse::<u32>().ok()?;
    secs.parse().ok()
}

/// The mark beside a report that the crash window could not show.
fn mark_of(report: &Path) -> PathBuf {
    report.with_extension(MARK_EXT)
}

/// The report files of `dir` (plain files only, never a link), oldest first.
pub fn list(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    let mut found: Vec<PathBuf> = entries.flatten().filter(|e| e.file_name().to_str().and_then(crashed_in).is_some() && e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.path()).collect();
    found.sort();
    found
}

/// The files of the reports of failed jobs in `dir` (plain files only), oldest first (CRASH-012).
pub fn list_jobs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    let mut found: Vec<PathBuf> = entries.flatten().filter(|e| e.file_name().to_str().and_then(job_time_in).is_some() && e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.path()).collect();
    found.sort();
    found
}

/// Write the report of a failed job as a new file `job-<time>-<n>.txt` of `dir`, for the user only, never over a file that is there (CRASH-012). It has no mark: the
/// window tells the person itself. The [`JOB_KEEP`] newest reports of jobs stay; the reports of crashes are not touched, so a job that fails again and again cannot
/// push out the report of a crash.
pub fn write_job(dir: &Path, report: &Report) -> io::Result<PathBuf> {
    fsutil::ensure_private_dir(dir)?;
    let bytes = report.to_text().into_bytes();
    for n in 1..100 {
        let path = dir.join(format!("{JOB_PREFIX}{:012}-{n}{EXT}", report.crashed));
        match fsutil::create_new_private(&path, &bytes) {
            Ok(()) => {
                let all = list_jobs(dir);
                for old in all.iter().take(all.len().saturating_sub(JOB_KEEP)) {
                    let _ = std::fs::remove_file(old);
                }
                return Ok(path);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("too many reports of one second"))
}

/// Write `report` as a new file of `dir`, for the user only; a file that is there is never replaced (a second crash in the same second gets the next number). The
/// folder is made for the user only. The [`KEEP`] newest reports stay. The path of the file.
#[cfg(test)]
pub fn write(dir: &Path, report: &Report) -> io::Result<PathBuf> {
    fsutil::ensure_private_dir(dir)?;
    let bytes = report.to_text().into_bytes();
    for n in 1..100 {
        let path = dir.join(report_name(report.crashed, n));
        match fsutil::create_new_private(&path, &bytes) {
            Ok(()) => {
                prune(dir, KEEP);
                return Ok(path);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("too many reports of one second"))
}

/// [`write`] for a crash: the report is born as one that was not shown. The mark is made first and the report after it, so a crash window that never draws
/// (a graphics driver that kills it, a hang) leaves the mark, and the next start of the normal window tells the person (CRASH-006). The crash window removes the
/// mark when it has drawn its first frame ([`dismiss`]). A mark whose report could not be written is removed again.
pub fn write_unseen(dir: &Path, report: &Report) -> io::Result<PathBuf> {
    fsutil::ensure_private_dir(dir)?;
    let bytes = report.to_text().into_bytes();
    for n in 1..100 {
        let path = dir.join(report_name(report.crashed, n));
        if path.symlink_metadata().is_ok() {
            continue;
        }
        mark_unseen(&path)?;
        match fsutil::create_new_private(&path, &bytes) {
            Ok(()) => {
                prune(dir, KEEP);
                return Ok(path);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                let _ = std::fs::remove_file(mark_of(&path));
                return Err(e);
            }
        }
    }
    Err(io::Error::other("too many reports of one second"))
}

/// Remove the oldest reports (and their marks) so that `keep` are left.
pub fn prune(dir: &Path, keep: usize) {
    let all = list(dir);
    for old in all.iter().take(all.len().saturating_sub(keep)) {
        let _ = std::fs::remove_file(mark_of(old));
        let _ = std::fs::remove_file(old);
    }
}

/// Read the report at `file`. The file is input (CRASH-005): it must be a plain file (not a link) of the folder `dir`, with a name of a report, no bigger than
/// [`MAX_FILE_BYTES`], plain text of the format of a report. The error says what is wrong, in words.
pub fn load(dir: &Path, file: &Path) -> Result<Report, String> {
    let meta = std::fs::symlink_metadata(file).map_err(|e| format!("the report cannot be read ({e})"))?;
    if !meta.file_type().is_file() {
        return Err("the report is not a plain file".to_string());
    }
    let dir = std::fs::canonicalize(dir).map_err(|e| format!("the folder of crash reports cannot be read ({e})"))?;
    let file = std::fs::canonicalize(file).map_err(|e| format!("the report cannot be read ({e})"))?;
    let named = file.file_name().and_then(|n| n.to_str()).is_some_and(|n| crashed_in(n).is_some() || job_time_in(n).is_some());
    if file.parent() != Some(dir.as_path()) || !named {
        return Err("the file is not in the folder of crash reports".to_string());
    }
    let text = fsutil::read_small_to_string(&file, MAX_FILE_BYTES).ok_or("the report could not be read, is too big or is not text")?;
    Report::parse(&text)
}

/// Is `file` a plain file with the name of a report, directly in the folder `dir`? Only such a file gets a mark.
pub fn is_report_in(dir: &Path, file: &Path) -> bool {
    let named = |p: &Path| p.file_name().and_then(|n| n.to_str()).and_then(crashed_in).is_some();
    match (std::fs::canonicalize(dir), std::fs::canonicalize(file)) {
        (Ok(d), Ok(f)) => f.parent() == Some(d.as_path()) && named(&f) && std::fs::symlink_metadata(file).is_ok_and(|m| m.file_type().is_file()),
        _ => false,
    }
}

/// The starts of the runs that have a report in `dir` (the `started` of each report that can be read): a run that did not end and has a report is explained by it.
pub fn started_times(dir: &Path) -> Vec<u64> {
    list(dir).iter().filter_map(|file| load(dir, file).ok()).map(|r| r.started).collect()
}

/// The times of the report before `current` (the newest one with an earlier name), for the rule of a repeat (CRASH-008).
pub fn previous_times(dir: &Path, current: &Path) -> Option<Times> {
    let name = current.file_name()?.to_os_string();
    let before = list(dir).into_iter().rev().find(|p| p.file_name().is_some_and(|n| n < name.as_os_str()))?;
    load(dir, &before).ok().map(|r| r.times())
}

/// The crash window could not show the report at `report`: the next start of the normal window does (CRASH-006).
pub fn mark_unseen(report: &Path) -> io::Result<()> {
    match fsutil::create_new_private(&mark_of(report), b"") {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        other => other,
    }
}

/// The reports of `dir` that were not shown and not dismissed, oldest first.
pub fn unseen(dir: &Path) -> Vec<PathBuf> {
    list(dir).into_iter().filter(|p| mark_of(p).exists()).collect()
}

/// The person has seen the notice of `report`: it is not shown again. The report stays.
pub fn dismiss(report: &Path) {
    let _ = std::fs::remove_file(mark_of(report));
}

/// Is `path` the folder `root` or a folder inside it (the only place [`crate::opener`] opens for the crash reports)?
pub fn is_inside(root: &Path, path: &Path) -> bool {
    match (std::fs::canonicalize(root), std::fs::canonicalize(path)) {
        (Ok(r), Ok(p)) => p.starts_with(r) && p.is_dir(),
        _ => false,
    }
}

/// Put the bytes of a list of tabs in a new file of `dir`, complete or not at all, for the user only, never over a file that is there (CRASH-008). `now` is
/// seconds since 1970. The path of the copy; nothing is dropped before this has succeeded.
pub fn save_tab_copy(dir: &Path, bytes: &[u8], now: u64) -> io::Result<PathBuf> {
    fsutil::ensure_private_dir(dir)?;
    for n in 1..100 {
        let path = dir.join(format!("tabs-{now:012}-{n}.json"));
        match fsutil::create_new_private(&path, bytes) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("too many copies of tab lists of one second"))
}
