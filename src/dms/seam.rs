//! The seam of the Paperless-ngx code (DMS-002, ADR-0061 decision 2): three operations in the terms of the
//! Shale Source Protocol (ADR-0056 decision 7, EXT-025: the document family), so that the module can move
//! into an extension later. The Paperless side never opens or writes a vault file: a download is handed
//! to the host as a [`Blob`] (a file in a private spool the host writes into the vault from), and an upload
//! takes a [`BlobHandle`] the host made. The window calls the download (#970) and the upload (#971) on the client directly; the
//! trait below is the shape the extension will have and is built for the tests only.

#[cfg(test)]
use super::client::Error;
use std::path::PathBuf;
#[cfg(test)]
use std::sync::atomic::AtomicBool;

#[cfg(all(test, unix))]
pub(crate) use super::client::Hit;

/// A fetched document: a private file the host copies from, and the name Shale built for it (DMS-018).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Blob {
    /// the private temporary file (removed by [`Blob::discard`])
    pub(crate) path: PathBuf,
    /// the vault file name: the title and `.pdf`, never a name from the server
    pub(crate) name: String,
    pub(crate) len: u64,
    /// lower-case hex SHA-256 of the file
    pub(crate) sha256: String,
}

impl Blob {
    /// Remove the temporary file (also when it is already gone).
    pub(crate) fn discard(self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// A file the host made for an upload: the vault file is never read by the Paperless side, it reads this copy.
#[derive(Clone, Debug)]
pub(crate) struct BlobHandle {
    pub(crate) path: PathBuf,
}

/// What an upload may set besides the file; every field is optional (a quick upload sets none, the server's defaults apply).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct UploadMeta {
    pub(crate) title: Option<String>,
    /// `YYYY-MM-DD`
    pub(crate) created: Option<String>,
    pub(crate) correspondent: Option<u64>,
    pub(crate) document_type: Option<u64>,
    pub(crate) tags: Vec<u64>,
    /// the id of the user who owns the new document (DMS-049); none: the server's default
    pub(crate) owner: Option<u64>,
    /// upload although the server has the same file already (DMS-020: only after the person said so)
    pub(crate) allow_duplicate: bool,
}

/// How an upload ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Uploaded {
    /// the server took it and made the document with this id
    Done { id: u64 },
    /// the server has this file already (nothing was sent)
    Duplicate { id: u64, title: String },
}

#[cfg(test)]
/// What a document source offers the host (EXT-025).
pub(crate) trait DocumentSource {
    /// `remote_search`: documents whose title matches, at most `limit` (its tests need a server, so not on Windows, #1250).
    #[cfg(unix)]
    fn remote_search(&self, query: &str, limit: usize) -> Result<Vec<Hit>, Error>;
    /// The blob export: the document as a private file (DMS-016, DMS-017).
    #[cfg(unix)]
    fn export_blob(&self, id: u64, title: &str) -> Result<Blob, Error>;
    /// The upload action on a host-provided blob handle; `cancel` is looked at between the waits of the task poll.
    fn upload(&self, file: &BlobHandle, meta: &UploadMeta, cancel: &AtomicBool) -> Result<Uploaded, Error>;
}
