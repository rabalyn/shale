//! The download of the newest tuda-ci from CTAN (TEX-006). `mirrors.ctan.org` is a redirector: it
//! sends each request to some mirror, and a mirror may be down or out of date. So the redirect is
//! followed once to a concrete mirror, the file is taken from it, and a failure that another mirror
//! can fix (it cannot be connected to, answers 403, 404 or 5xx) is retried on a fresh mirror,
//! [`MIRROR_TRIES`] tries in all, as the TeX Live install does (TEX-002). A mirror the redirector
//! names again is not asked again, but the try counts. An address that does not redirect is its own
//! mirror and is tried once.
//!
//! **The host only downloads** (EXT-273): the archive is read by the LaTeX add-on's helper, not
//! here. A mirror may send an archive that is cut off or no archive at all; the helper says so
//! (`broken_archive`) and [`Tries::broken`] counts that as a failure of that mirror, so the next
//! [`fetch`] takes the file from another one. The tries are the same [`MIRROR_TRIES`] for
//! downloads and broken archives together.

use super::install::{download, Handle, Stage, MIRROR_TRIES};
use crate::proc_run::{self as proc, Ending};
use std::path::Path;
use std::time::Duration;

/// Where `url` leads: the address it redirects to, or `None` for an address that answers itself.
/// An error when the address cannot be reached at all (no mirror can help then).
fn redirect_target(handle: &Handle, url: &str) -> Result<Option<String>, String> {
    let protos = if url.starts_with("http://") { "=http,https" } else { "=https" };
    // no redirect is followed (the address it leads to is only printed) and nothing is written but `/dev/null` (SEC-060)
    // the core checks the host as for every hop of a download (SEC-066); curl has no network and the connection broker resolves and
    // checks the host itself (SEC-071); where there is no broker (Windows) there is no network
    let origin = crate::http_curl::check_url(url)?;
    let pin = crate::http_redirect::hop_pin(&origin, true, &crate::http_redirect::SYSTEM)?;
    let fetch = crate::sandbox::curl::Fetch { url, output_dir: None, timeout: Duration::from_secs(60), max_bytes: None, read_also: &[] };
    let (mut c, endpoint) = crate::sandbox::curl::confined_curl(&fetch, pin.target, "ctan", crate::netlimits::RUN_BUDGET)?;
    c.args(["-q", "-sS", "--max-redirs", "0"]);
    c.args(crate::sandbox::curl::proxy_args(&endpoint));
    c.args(["--proto", protos, "--proto-redir", protos, "--connect-timeout", "20", "--max-time", "60", "-o"]).arg(null_device()).args(["-w", "%{http_code} %{redirect_url}\n"]).arg(url);
    let run = proc::run(c, Duration::from_secs(120), Some(&handle.cancel), |_| {}).map_err(|e| format!("could not run curl ({e}) — is curl installed?"))?;
    match run.ending {
        Ending::Cancelled => Err("cancelled".into()),
        Ending::TimedOut => Err(format!("{url} did not answer")),
        Ending::Exited(Some(0)) => {
            let line = run.tail.iter().rev().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or("");
            let (code, to) = line.split_once(' ').unwrap_or((line, ""));
            let to = to.trim();
            let https_only = !url.starts_with("http://");
            let allowed = to.starts_with("https://") || (!https_only && to.starts_with("http://"));
            if code.starts_with('3') && !to.is_empty() {
                if allowed {
                    Ok(Some(to.to_string()))
                } else {
                    Err(format!("{url} sent the download to {to}, which is not an https address"))
                }
            } else {
                Ok(None)
            }
        }
        Ending::Exited(code) => Err(crate::sandbox::policies::etc::with_store_hint(code.unwrap_or(0), format!("{url} could not be reached: {}", run.tail_text()))),
    }
}

fn null_device() -> &'static str {
    if cfg!(windows) {
        "NUL"
    } else {
        "/dev/null"
    }
}

/// The curl exit code and the HTTP status in a download error, if it has them.
fn curl_code(err: &str) -> Option<u32> {
    let rest = &err[err.find("curl: (")? + "curl: (".len()..];
    let code: i32 = rest[..rest.find(')')?].parse().ok()?;
    // through the connection broker a dead mirror is exit 97 and the broker's reply (SEC-071): the exit code of a direct connection
    u32::try_from(crate::sandbox::curl::unbrokered_exit(code, rest)).ok()
}

fn http_status(err: &str) -> Option<u32> {
    let rest = &err[err.find("returned error: ")? + "returned error: ".len()..];
    rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

/// Whether another mirror can fix a failed download: the mirror cannot be reached (curl exit codes
/// for resolving, connecting, timeouts, TLS and broken transfers) or it answered 403, 404 or 5xx.
pub(super) fn another_mirror_can_help(err: &str) -> bool {
    if err.starts_with("the download took too long") {
        return true;
    }
    match curl_code(err) {
        Some(22) => http_status(err).is_some_and(|s| s == 403 || s == 404 || s >= 500),
        Some(c) => matches!(c, 6 | 7 | 18 | 28 | 35 | 51 | 52 | 55 | 56 | 60 | 92),
        None => false,
    }
}

/// What went wrong with one mirror, in plain words.
fn describe(err: &str) -> String {
    if err.starts_with("the download took too long") {
        return "it took too long".into();
    }
    match curl_code(err) {
        Some(6) => "its name could not be resolved".into(),
        Some(7) => "it could not be connected to".into(),
        Some(28) => "it did not answer in time".into(),
        Some(60) => crate::sandbox::policies::etc::with_store_hint(60, "no secure connection could be made to it".into()),
        Some(35 | 51) => "no secure connection could be made to it".into(),
        Some(18 | 52 | 55 | 56 | 92) => "the transfer broke off".into(),
        Some(22) => http_status(err).map_or_else(|| "it refused the download".into(), |s| format!("it answered with the error {s}")),
        _ => err.split_once("failed: ").map_or(err, |(_, why)| why).trim().to_string(),
    }
}

/// The mirrors tried so far for one import: what failed and why, how many tries are used, and the mirror the last archive came from.
#[derive(Default)]
pub(super) struct Tries {
    failed: Vec<(String, String)>,
    used: usize,
    /// whether the address redirected (an address that does not is its own mirror and is tried once)
    redirected: bool,
    mirror: String,
}

impl Tries {
    /// The archive of the last [`fetch`] could not be read by the helper (`why`): that mirror failed, and another one is asked when a try is left (`Ok`: call [`fetch`] again). When
    /// no try is left, or the address is no redirector, the error says what went wrong.
    pub(super) fn broken(&mut self, why: &str) -> Result<(), String> {
        if !self.redirected {
            return Err(format!("the archive is broken: {why}"));
        }
        self.failed.push((std::mem::take(&mut self.mirror), "it sent a broken archive".into()));
        if self.used >= MIRROR_TRIES {
            return Err(with_failures(String::new(), &self.failed));
        }
        Ok(())
    }
}

/// Download `url` to `archive_file` (the stage Fetch) from a mirror that is not yet in `tries`: a failure another mirror can fix is noted and the next mirror is asked, while the
/// [`MIRROR_TRIES`] of `tries` last. Gives the mirror the file came from. The file is not read here. See the module for the tries.
pub(super) fn fetch(handle: &Handle, url: &str, archive_file: &Path, tries: &mut Tries) -> Result<String, String> {
    while tries.used < MIRROR_TRIES {
        tries.used += 1;
        handle.stage(Stage::Fetch);
        let redirected = redirect_target(handle, url).map_err(|e| with_failures(e, &tries.failed))?;
        tries.redirected = redirected.is_some();
        let mirror = redirected.clone().unwrap_or_else(|| url.to_string());
        if tries.failed.iter().any(|(m, _)| *m == mirror) {
            tries.failed.push((mirror, "the redirector named it again, so it was not asked again".into()));
            continue;
        }
        match download(handle, &mirror, archive_file) {
            Ok(()) => {
                tries.mirror = mirror.clone();
                return Ok(mirror);
            }
            Err(e) if redirected.is_none() || !another_mirror_can_help(&e) => return Err(if redirected.is_none() { e } else { with_failures(e, &tries.failed) }),
            Err(e) => tries.failed.push((mirror, describe(&e))),
        }
    }
    Err(with_failures(String::new(), &tries.failed))
}

/// The error with the mirrors tried before it, one per line.
fn with_failures(last: String, failed: &[(String, String)]) -> String {
    if failed.is_empty() {
        return last;
    }
    let list: Vec<String> = failed.iter().map(|(m, why)| format!("- {m}: {why}")).collect();
    let head = format!("the download from CTAN failed on {} mirror{}:\n{}", failed.len(), if failed.len() == 1 { "" } else { "s" }, list.join("\n"));
    if last.is_empty() {
        head
    } else {
        format!("{head}\nand then: {last}")
    }
}
