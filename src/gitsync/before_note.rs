//! The remote tip this device last finished taking in (SEC-033, CHAT-449, SYNC-128).
//!
//! A marker of a purge is believed only when the remote's branch is **not** a plain continuation of what the device had before the
//! fetch (SEC-033): otherwise anybody who can push could append a commit with a marker that names a file or a message that only this device's unpushed
//! commits hold, and have it deleted. That "before the fetch" is the remote-tracking branch as it stood when the sync started, which a try that
//! failed after its fetch has moved on. So the sync keeps it: before the fetch it writes a note into the git folder (`shale-before.json`: the remote's
//! address, the branch and the tip, or none when there was none) **when no fitting note is there**, and removes it when the taking in is
//! done (`adopt` returned, a rewrite taken in or none found). A failure or a crash after the fetch leaves it, so the next sync compares with the true earlier tip.
//! A note for another remote or branch, one that cannot be read and one whose commit is gone are never believed: the tip of the moment is used, which is
//! the strict rule of SEC-033 and never a "rewrite" by itself.
//!
//! What is not covered: a `git fetch` that a person or another program runs in the vault between two syncs moves the remote-tracking branch with no
//! note written (the sync has not started), so the next sync takes the tip that fetch left as its `before` and judges a rewrite on it as a continuation:
//! the old safe behaviour of before this note (an open point: the old history of this device may then be merged and pushed back).

use crate::git::{self, rev, Git};
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(AsRef::<OsStr>::as_ref(&$a)),*] };
}

const NOTE: &str = "shale-before.json";

#[derive(Serialize, Deserialize)]
struct Note {
    remote: String,
    branch: String,
    tip: Option<String>,
}

fn note_path(git: &Git, vault: &Path) -> Result<PathBuf, String> {
    Ok(vault.join(git.ok(vault, args!["rev-parse", "--git-path", NOTE])?.text()))
}

/// What a note of this remote and branch says: `Some(tip)` (the tip may be None: the device had none), or None when there is no usable note
/// (absent, unreadable, for another remote or branch, or its commit is gone).
fn read(git: &Git, vault: &Path, remote: &str, branch: &str) -> Result<Option<Option<String>>, String> {
    let path = note_path(git, vault)?;
    let Ok(bytes) = crate::fsutil::read(&path) else { return Ok(None) };
    let Ok(note) = serde_json::from_slice::<Note>(&bytes) else { return Ok(None) };
    if note.remote != remote || note.branch != branch {
        return Ok(None);
    }
    if let Some(tip) = &note.tip {
        if rev(git, vault, tip)?.is_none() {
            return Ok(None);
        }
    }
    Ok(Some(note.tip))
}

/// Before the fetch: the tip to judge a purge's marker against, `current` (the remote-tracking branch now, None for none) unless a note keeps an
/// earlier one. With no usable note one is written, so a failure to write it stops the sync before it fetches.
pub(super) fn before(git: &Git, vault: &Path, branch: &str, current: Option<&str>) -> Result<Option<String>, String> {
    let Some(remote) = git::remote_url(git, vault) else { return Ok(current.map(str::to_string)) };
    if let Some(kept) = read(git, vault, &remote, branch)? {
        return Ok(kept);
    }
    let path = note_path(git, vault)?;
    let bytes = serde_json::to_vec(&Note { remote, branch: branch.to_string(), tip: current.map(str::to_string) }).map_err(|e| e.to_string())?;
    crate::fsutil::write_atomic(&path, &bytes).map_err(|e| format!("could not write {}: {e}", path.display()))?;
    Ok(current.map(str::to_string))
}

/// The taking in is done: the note goes (the next sync writes one for the tip it starts from).
pub(super) fn done(git: &Git, vault: &Path) -> Result<(), String> {
    let path = note_path(git, vault)?;
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("could not remove {}: {e}", path.display())),
        _ => Ok(()),
    }
}
