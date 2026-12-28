//! Running git for a publish so that Cancel can stop it (SITE-065): `Git::run_until` starts the
//! program like every git of Shale (no prompts, a clean environment), and a request to stop
//! kills it between two looks. A publish that is stopped never moved the remote's branch: the
//! push is the last step and git changes the remote's ref only when it has everything.

use super::Failure;
use crate::busy::Cancel;
use crate::git::{Git, Out};
use std::ffi::OsStr;
use std::path::Path;

/// Run `git -C dir args…` and wait for it; a request to stop kills it and gives [`Failure::Cancelled`].
pub(super) fn run(git: &Git, dir: &Path, args: &[&OsStr], cancel: &Cancel) -> Result<Out, Failure> {
    git.run_until(dir, args, cancel).map_err(Failure::Error)?.ok_or(Failure::Cancelled)
}

/// [`run`], and a failed command is an error with git's own message.
pub(super) fn ok(git: &Git, dir: &Path, args: &[&OsStr], cancel: &Cancel) -> Result<Out, Failure> {
    let o = run(git, dir, args, cancel)?;
    if o.ok {
        return Ok(o);
    }
    let what = args.iter().take(3).map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" ");
    Err(Failure::Error(if o.stderr.is_empty() { format!("git {what} failed") } else { format!("git {what}: {}", o.stderr) }))
}
