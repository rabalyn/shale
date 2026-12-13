//! The files of a `--dev` run (DEV-150, DEV-151): where they are, how they are named, how big one may grow, and how many are kept.

use std::io::Write;
use std::path::{Path, PathBuf};

/// A dev log stops growing at this many bytes (DEV-151).
pub const MAX_BYTES: u64 = 50 * 1024 * 1024;

/// How many dev logs the folder keeps when a run starts (DEV-151).
pub const KEEP: usize = 10;

/// The last line of a file that reached its cap: `{"kind":"truncated"}` and a newline (the event [`super::Event::Truncated`]).
pub const TRUNCATED_LINE: &[u8] = b"{\"kind\":\"truncated\"}\n";

/// The folder of the dev logs: `dev-logs` next to the troubleshooting key recording, in Shale's cache folder (DEV-150).
pub fn dir() -> PathBuf {
    crate::config::input_log_path().with_file_name("dev-logs")
}

/// `yyyymmdd-hhmmss` of a time in UTC.
fn utc_stamp(secs: u64) -> String {
    let secs = i64::try_from(secs).unwrap_or(i64::MAX / 2);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// The name of the log of a run that starts at this Unix time: `<UTC yyyymmdd-hhmmss>.jsonl`.
pub fn file_name(secs: u64) -> String {
    format!("{}.jsonl", utc_stamp(secs))
}

/// Is this exactly the name of a dev log (`yyyymmdd-hhmmss.jsonl`, digits only)? Pruning touches nothing else.
pub fn is_log_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".jsonl") else { return false };
    let b = stem.as_bytes();
    b.len() == 15 && b[8] == b'-' && b.iter().enumerate().all(|(i, c)| i == 8 || c.is_ascii_digit())
}

/// Keep the `keep` newest dev logs of `dir` and remove the older ones; the names sort by time. Only plain files whose names
/// [`is_log_name`] are looked at, in `dir` itself. Returns how many were removed.
pub fn prune(dir: &Path, keep: usize) -> std::io::Result<usize> {
    let mut names: Vec<String> = std::fs::read_dir(dir)?.filter_map(Result::ok).filter(|e| e.file_type().is_ok_and(|t| t.is_file())).filter_map(|e| e.file_name().into_string().ok()).filter(|n| is_log_name(n)).collect();
    names.sort();
    let extra = names.len().saturating_sub(keep);
    Ok(names[..extra].iter().filter(|n| std::fs::remove_file(dir.join(n)).is_ok()).count())
}

/// A sink that takes whole lines until `cap` bytes would be passed, then writes [`TRUNCATED_LINE`] and drops everything after.
pub struct CappedWriter<W: Write> {
    inner: W,
    cap: u64,
    written: u64,
    /// the start of a line that is not complete yet
    partial: Vec<u8>,
    stopped: bool,
}

impl<W: Write> CappedWriter<W> {
    pub fn new(inner: W, cap: u64) -> Self {
        CappedWriter { inner, cap, written: 0, partial: vec![], stopped: false }
    }

    /// The sink, when the writer is done (tests).
    #[cfg(test)]
    pub fn into_inner(self) -> W {
        self.inner
    }

    fn line(&mut self, line: &[u8]) -> std::io::Result<()> {
        if self.stopped {
            return Ok(());
        }
        // the marker must fit under the cap too
        if self.written + line.len() as u64 + TRUNCATED_LINE.len() as u64 > self.cap {
            self.stopped = true;
            // the event itself, so the marker is always a line of the format (a test holds it to TRUNCATED_LINE, whose length is counted above)
            let mut marker = serde_json::to_vec(&super::Event::Truncated)?;
            marker.push(b'\n');
            return self.inner.write_all(&marker);
        }
        self.written += line.len() as u64;
        self.inner.write_all(line)
    }
}

impl<W: Write> Write for CappedWriter<W> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.stopped {
            return Ok(data.len());
        }
        self.partial.extend_from_slice(data);
        while let Some(end) = self.partial.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.partial.drain(..=end).collect();
            self.line(&line)?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}
