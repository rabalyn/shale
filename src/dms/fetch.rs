//! A download into the vault (DMS-040 to DMS-045): the task that fetches the document, and what happens when it has arrived: the
//! file is written by the host into the media folder (`media::save_bytes`, DMS-041) and its origin is recorded (DMS-042); a
//! copy that is there already is linked instead of saved again (DMS-044). The note's placeholder is replaced by the window
//! (`app/dms.rs`).

use super::client::{Client, Error};
use super::origin::{self, Origin};
use super::seam::Blob;
use super::transfer::MAX_FILE_BYTES;
use crate::busy::{Busy, Job, Key};
use crate::secret::Secret;
use std::path::{Path, PathBuf};

/// The download of one document as a task of the busy registry (DMS-045).
pub const PAPERLESS_DOWNLOAD: Key = Key::new("paperless-download");

/// A download that runs: where its placeholder link waits.
pub struct Running {
    pub id: u64,
    pub title: String,
    /// the note with the placeholder
    pub note: PathBuf,
    /// the vault it was started in: a download that ends in another vault saves nothing
    pub vault: PathBuf,
    /// the server's address when it started
    pub base: String,
    /// the text of the placeholder link in the note
    pub link: String,
    pub job: Job<Result<Blob, Error>>,
}

/// Start the download of a document as a task that Cancel stops before it begins (the transfer itself is one request);
/// `None`: this document is being downloaded already.
pub fn start(busy: &Busy, base: &str, token: Secret, id: u64, title: &str, notify: impl FnOnce() + Send + 'static) -> Option<Job<Result<Blob, Error>>> {
    let (base, title) = (base.to_string(), title.to_string());
    busy.spawn_cancellable(
        PAPERLESS_DOWNLOAD.with(&id.to_string()),
        "Downloading the document from Paperless…",
        move |cancel| {
            if cancel.is_cancelled() {
                return Err(Error::Refused("cancelled".into()));
            }
            Client::new(&base, token)?.download(id, &title, MAX_FILE_BYTES)
        },
        notify,
    )
}

/// What became of a downloaded file.
#[derive(Debug, PartialEq, Eq)]
pub struct Saved {
    /// the file in the vault, relative
    pub rel: PathBuf,
    /// a copy that was there already (DMS-044): nothing was written
    pub reused: bool,
}

/// Put the downloaded file into the vault's media folder and record where it came from; the temporary file is removed in
/// every case. A copy of the same document with the same bytes that is still in the vault is reused.
pub fn save(tree: &crate::git::TreeGuard, root: &Path, blob: Blob, base: &str, id: u64, now: i64, date: (i32, u32, u32)) -> std::io::Result<Saved> {
    let result = save_inner(tree, root, &blob, base, id, now, date);
    blob.discard();
    result
}

fn save_inner(tree: &crate::git::TreeGuard, root: &Path, blob: &Blob, base: &str, id: u64, now: i64, date: (i32, u32, u32)) -> std::io::Result<Saved> {
    if let Some(o) = origin::existing(root, id, base, &blob.sha256) {
        return Ok(Saved { rel: PathBuf::from(o.file), reused: true });
    }
    let bytes = crate::limits::read_capped(&blob.path, MAX_FILE_BYTES)?;
    // the name always ends in `.pdf` (`vault_name`); the file is marked as coming from the server (SEC-091)
    let rel = crate::media::save_bytes(tree, root, &crate::opener::remote_file_name(&blob.name), &bytes, date)?;
    let _ = crate::opener::mark_downloaded(&root.join(&rel), Some(base));
    origin::record(tree, root, Origin { file: crate::vault::rel_to_string(&rel), id, base: base.to_string(), downloaded: now, sha256: blob.sha256.clone() })?;
    Ok(Saved { rel, reused: false })
}

#[cfg(all(test, unix))]
#[path = "fetch_tests.rs"]
mod tests;
