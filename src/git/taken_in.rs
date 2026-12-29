//! The remote tip this device last finished taking in (SEC-033, CHAT-449, SYNC-128).
//!
//! A marker of a purge is believed only when the remote's branch is **not** a plain continuation of what the device had before the fetch (SEC-033):
//! otherwise anybody who can push could append a commit with a marker that names a file or a message that only this device's unpushed commits hold, and
//! have it deleted. That "before the fetch" must not be the remote-tracking branch of the moment, which a try that failed after its fetch, or a `git fetch`
//! that a person ran by hand, has moved on. So the device keeps it in a note of the git folder, `shale-before.json`: the remote's address (without
//! passwords, `hide_passwords`), the branch and the tip, or none when the device had none. The note is **never removed, it is moved on**:
//!
//! - [`before`] (before a fetch) returns the note's tip, and writes a note with the tip of the moment only when no usable note is there (the first sync
//!   after an update, a note for another remote or branch, an unreadable one, one whose commit is gone: none of them is ever believed as "a rewrite");
//! - [`moved_on`] writes it again, atomically, with a tip that is taken in: after `adopt` returned (a rewrite taken in, none found, or the device already
//!   level with the remote), after a push, and after the device's own purge pushed its rewrite. Where the device is level with the remote (the person
//!   pulled by hand: HEAD is the remote's tip) there is nothing of its own that a marker could delete or that could be merged back, so moving on is right.
//!
//! A failing write of the moved-on note: the old note would be a tip older than the truth. Before a plain continuation that is the safe side (the older tip is
//! an ancestor of every later tip, so the continuation check stays true, and a rebase base `before..HEAD` only holds commits that are pushed already, which git
//! drops as applied or merges without doubling or conflicts that end in a conflict copy). After a rewrite was taken in, or from the "had none" note, an older
//! tip is not safe (the rewritten history does not descend from it): so a note that cannot be written is removed, and the next sync starts from the tip it
//! finds; if even that fails after a rewrite was taken in, the sync stops with an error.

use super::{hide_passwords, remote_url, rev, Git, REMOTE};
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(AsRef::<OsStr>::as_ref(&$a)),*] };
}

const NOTE: &str = "shale-before.json";
/// Set in the git configuration when the note could neither be written nor removed: [`before`] does not believe the note then, until a note is written.
const STALE: &str = "shale.takenInStale";

#[derive(Serialize, Deserialize)]
struct Note {
    /// The address of the remote with its passwords hidden.
    remote: String,
    branch: String,
    tip: Option<String>,
}

fn note_path(git: &Git, vault: &Path) -> Result<PathBuf, String> {
    Ok(vault.join(git.ok(vault, args!["rev-parse", "--git-path", NOTE])?.text()))
}

fn key(git: &Git, vault: &Path) -> Option<String> {
    remote_url(git, vault).map(|u| hide_passwords(&u))
}

/// What a note of this remote and branch says: `Some(tip)` (the tip may be None: the device had none), or None when there is no usable note.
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

fn write(git: &Git, vault: &Path, remote: String, branch: &str, tip: Option<&str>) -> Result<(), String> {
    let path = note_path(git, vault)?;
    let bytes = serde_json::to_vec(&Note { remote, branch: branch.to_string(), tip: tip.map(str::to_string) }).map_err(|e| e.to_string())?;
    crate::fsutil::write_atomic(&path, &bytes).map_err(|e| format!("could not write {}: {e}", path.display()))?;
    let _ = git.run(vault, args!["config", "--unset-all", STALE]);
    Ok(())
}

fn stale(git: &Git, vault: &Path) -> bool {
    git.run(vault, args!["config", "--get", STALE]).is_ok_and(|o| o.ok)
}

/// Before the fetch: the tip to judge a purge's marker against. The note's tip when a usable note is there, else `current` (the remote-tracking branch now,
/// None for none), written as the note: a failure to write it stops the sync before it fetches.
pub fn before(git: &Git, vault: &Path, branch: &str, current: Option<&str>) -> Result<Option<String>, String> {
    let Some(remote) = key(git, vault) else { return Ok(current.map(str::to_string)) };
    // (a note that could not be kept up after a rewrite is not believed: the tip of the moment is the strict rule)
    if !stale(git, vault) {
        if let Some(kept) = read(git, vault, &remote, branch)? {
            return Ok(kept);
        }
    }
    write(git, vault, remote, branch, current)?;
    Ok(current.map(str::to_string))
}

/// `tip` is taken in (`rewrote`: a rewrite of the history was part of it): the note moves on to it. The note never names a commit the remote does not have:
/// a tip that is neither the remote-tracking branch nor an ancestor of it (a snapshot of the file history committed after the push, a commit of the
/// person) is refused, nothing is written (it would be no ancestor of the next remote tip, and a forged marker would count as a rewrite). A write that fails
/// is not the end of the sync (see the module): the note is removed instead; when that fails too the configuration says that the note is not to be believed
/// (`STALE`), and only after a rewrite was taken in it is an error as well.
pub fn moved_on(git: &Git, vault: &Path, branch: &str, tip: &str, rewrote: bool) -> Result<(), String> {
    let Some(remote) = key(git, vault) else { return Ok(()) };
    let on_remote = match rev(git, vault, &format!("refs/remotes/{REMOTE}/{branch}"))? {
        Some(r) => r == tip || git.run(vault, args!["merge-base", "--is-ancestor", tip, r])?.ok,
        None => false,
    };
    if !on_remote {
        tracing::info!("the note of the tip taken in stays: {tip} is not on the remote");
        return Ok(());
    }
    let Err(e) = write(git, vault, remote, branch, Some(tip)) else { return Ok(()) };
    let path = note_path(git, vault)?;
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(r) if r.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(r) => {
            let _ = git.run(vault, args!["config", STALE, "true"]);
            if rewrote {
                Err(format!("{e}; and the old note could not be removed either ({r}): a rewrite of the history was taken in, but the note of it could not be kept; the next sync does not believe the old note"))
            } else {
                Ok(())
            }
        }
    }
}
