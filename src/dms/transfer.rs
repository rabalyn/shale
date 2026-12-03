//! Download of a document into a private temporary file (DMS-016 to DMS-018): the archived PDF/A only, within a size cap, its
//! type checked from its bytes and a file name of Shale's own; the vault file name is built from the title. (The upload is
//! `upload.rs`.)

use super::client::{Body, Client, Error};
use super::seam::Blob;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

/// The biggest file downloaded or uploaded (DMS-016).
pub(crate) const MAX_FILE_BYTES: u64 = 100 << 20;
/// The most bytes of a file name taken from a title (DMS-018).
const NAME_MAX: usize = 80;

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A name for a temporary file that only this call knows: no part of it comes from the server or from the person's file.
pub(super) fn temp_name(kind: &str, ext: &str) -> String {
    format!("{kind}-{}-{}.{ext}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst))
}

/// The vault file name of a downloaded document: its title as one plain line, cut and cleaned by the vault's name rules,
/// and `.pdf` (the type found in the bytes). The `Content-Disposition` header is never read (DMS-018).
pub(crate) fn vault_name(title: &str) -> String {
    let stem = crate::markdown::sanitize_note_name_max(&crate::remote_text::plain_name(title), NAME_MAX - ".pdf".len());
    format!("{}.pdf", if stem.is_empty() { "document" } else { stem.as_str() })
}

/// The type of a file from its first bytes: only a PDF is a download (DMS-017), anything else is named.
fn sniff(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"%PDF-") {
        "pdf"
    } else if bytes.starts_with(b"PK\x03\x04") {
        "a zip or Office file"
    } else if bytes.starts_with(b"<") || bytes.starts_with(b"{") {
        "text (a web page or an error message)"
    } else if bytes.starts_with(b"\x89PNG") || bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "a picture"
    } else {
        "an unknown type"
    }
}

impl Client {
    /// The folder of the private temporary files of a download and an upload (DMS-016, DMS-019): the client's own, else Shale's
    /// private folder; made when it is not there.
    pub(super) fn temp_dir(&self) -> Result<PathBuf, Error> {
        let dir = match &self.temp {
            Some(d) => d.clone(),
            None => crate::fsutil::private_temp_root("shale-paperless").map_err(|e| Error::Refused(format!("the temporary folder cannot be made: {e}")))?,
        };
        std::fs::create_dir_all(&dir).map_err(|e| Error::Refused(format!("the temporary folder cannot be made: {e}")))?;
        Ok(dir)
    }

    /// The archived PDF/A of a document into a private temporary file (DMS-016): the answer is cut at `max_bytes` (curl
    /// refuses a longer one from its announced length and stops reading at the limit), must start with `%PDF-`, and is
    /// written to a name of our own. The original file is never asked for.
    pub(crate) fn download(&self, id: u64, title: &str, max_bytes: u64) -> Result<Blob, Error> {
        let r = self.request("GET", &format!("/api/documents/{id}/download/"), &Body::None, 3, max_bytes)?;
        if !r.body.starts_with(b"%PDF-") {
            return Err(Error::Parse(format!("the file is not a PDF but {}", sniff(&r.body))));
        }
        let dir = self.temp_dir()?;
        let path = dir.join(temp_name("download", "pdf"));
        crate::fsutil::create_new_private(&path, &r.body).map_err(|e| {
            let _ = std::fs::remove_file(&path);
            Error::Refused(format!("the file cannot be saved: {e}"))
        })?;
        Ok(Blob { path, name: vault_name(title), len: r.body.len() as u64, sha256: crate::pdf::tex::archive::sha256_hex(&r.body) })
    }
}
