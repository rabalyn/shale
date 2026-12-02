//! The app's side of the layout helper (MERM-019, SEC-064): start `shale --mermaid-layout` confined, hand it one
//! request, read one answer and kill it at 2 s. A thread cannot be killed; a process can, and the confinement of
//! `program::confined` (ADR-0055) applies to it like to every other program that works on outside data.

use super::helper::{Request, Response, ARG};
use super::{fonts, limits};
use crate::program;
use crate::sandbox::policies;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

/// How long the helper may take before it is killed (MERM-019).
pub const TIMEOUT: Duration = Duration::from_secs(2);
/// The most the app reads from the helper; a diagram within the limits is far smaller.
pub const MAX_ANSWER: u64 = 8 * 1024 * 1024;

/// Why a diagram could not be had from the helper; each is the one line under the code block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// the helper did not finish in time and was killed
    TimedOut,
    /// the helper did not start, crashed or answered nonsense
    Broken(String),
    /// the answer is too big
    TooBig,
}

impl Failure {
    pub fn reason(&self) -> String {
        match self {
            Failure::TimedOut => format!("drawing the diagram took more than {} seconds and was stopped", TIMEOUT.as_secs()),
            Failure::Broken(why) => format!("the diagram could not be drawn: {why}"),
            Failure::TooBig => "the drawing of the diagram is too big".to_string(),
        }
    }
}

/// Feed `input` to `child`, read its standard output (at most `max` bytes) and wait for it for `timeout`; a child that is
/// still running then is killed and reaped. The caller made the child with piped standard input and output.
pub fn collect(mut child: Child, input: Vec<u8>, max: u64, timeout: Duration) -> Result<Vec<u8>, Failure> {
    let broken = |what: &str, e: std::io::Error| Failure::Broken(format!("{what}: {e}"));
    let mut stdin = child.stdin.take().ok_or_else(|| Failure::Broken("no standard input".to_string()))?;
    let mut stdout = child.stdout.take().ok_or_else(|| Failure::Broken("no standard output".to_string()))?;
    // both pipes are served on threads of their own: a child that does not read its input must not block the wait
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = stdout.by_ref().take(max + 1).read_to_end(&mut bytes);
        (bytes, result)
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if start.elapsed() >= timeout => break None,
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(e) => return Err(broken("waiting for the helper", e)),
        }
    };
    let Some(status) = status else {
        let _ = child.kill();
        let _ = child.wait();
        // the pipes are closed with the process: the threads end
        let _ = writer.join();
        let _ = reader.join();
        return Err(Failure::TimedOut);
    };
    let _ = writer.join();
    let (bytes, read) = reader.join().map_err(|_| Failure::Broken("the reader of the answer crashed".to_string()))?;
    if let Err(e) = read {
        return Err(broken("reading the answer", e));
    }
    if bytes.len() as u64 > max {
        return Err(Failure::TooBig);
    }
    if !status.success() {
        return Err(Failure::Broken(format!("the helper ended with {status}")));
    }
    Ok(bytes)
}

/// Draw `req` with the helper `exe` (Shale's own executable) confined, its fonts cached below `cache_home`, killed at
/// `timeout`. Every failure is the line that is shown under the code block.
pub fn run(exe: &Path, req: &Request, cache_home: &Path, timeout: Duration) -> Response {
    if let Err(why) = limits::check_text(&req.text) {
        return Response::Failed(why);
    }
    let Ok(input) = serde_json::to_vec(req) else { return Response::Failed(Failure::Broken("the request cannot be written".to_string()).reason()) };
    // the one place the helper writes; made here, so the confined helper needs no right to make folders elsewhere
    let _ = std::fs::create_dir_all(fonts::font_cache(cache_home));
    let policy = policies::mermaid_layout(exe, cache_home);
    let mut cmd = program::confined(exe, &policy);
    cmd.arg(ARG).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    fonts::set_cache_home(&mut cmd, cache_home);
    let child = match program::spawn(&mut cmd) {
        Ok(c) => c,
        Err(e) => return Response::Failed(Failure::Broken(format!("the helper did not start: {e}")).reason()),
    };
    match collect(child, input, MAX_ANSWER, timeout).and_then(|bytes| serde_json::from_slice::<Response>(&bytes).map_err(|e| Failure::Broken(format!("the answer is not readable: {e}")))) {
        Ok(r) => r,
        Err(f) => Response::Failed(f.reason()),
    }
}

/// [`run`] with Shale's own executable, the fonts below [`fonts::cache_home`] and the time limit of [`TIMEOUT`]: what the
/// screen and the exports ask.
pub fn run_own(req: &Request) -> Response {
    match std::env::current_exe() {
        Ok(exe) => run(&exe, req, &fonts::cache_home(), TIMEOUT),
        Err(e) => Response::Failed(format!("the diagram could not be drawn: the path of Shale is not known: {e}")),
    }
}

#[cfg(test)]
#[path = "run_tests.rs"]
mod tests;
