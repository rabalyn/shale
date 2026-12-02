//! Download and upload of documents (DMS-016 to DMS-021) and the seam of DMS-002 on the client.
//!
//! A download is the archived PDF/A only; it passes a size cap, a type check from its bytes and lands in a
//! private temporary file with a name of Shale's own; the vault file name is built from the title. An upload
//! sends a private temporary copy (SEC-026) after a checksum duplicate check, and polls the server's task.

use super::client::{id_of, Body, Client, Error};
use super::seam::{Blob, BlobHandle, DocumentSource, Hit, UploadMeta, Uploaded};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// The biggest file downloaded or uploaded (DMS-016).
pub(crate) const MAX_FILE_BYTES: u64 = 100 << 20;
/// The most bytes of a file name taken from a title (DMS-018).
const NAME_MAX: usize = 80;
/// The biggest JSON answer of the upload and task calls.
const MAX_SMALL_JSON: u64 = 1 << 20;
/// The task poll gives up after this many seconds of waiting (DMS-021).
const POLL_TOTAL_SECS: u64 = 300;
/// The longest wait between two polls, in seconds.
const POLL_MAX_WAIT: u64 = 10;

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A name for a temporary file that only this call knows: no part of it comes from the server or from the person's file.
fn temp_name(kind: &str, ext: &str) -> String {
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

/// The type an upload names to the server, from the file's extension; the server decides by the bytes anyway.
fn mime_of(ext: &str) -> &'static str {
    match ext {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "tif" | "tiff" => "image/tiff",
        "webp" => "image/webp",
        "txt" => "text/plain",
        "csv" => "text/csv",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        _ => "application/octet-stream",
    }
}

/// A file extension that can stand in a temporary file name: ASCII letters and digits only, at most 5.
fn plain_ext(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).filter(|e| !e.is_empty() && e.len() <= 5 && e.bytes().all(|b| b.is_ascii_alphanumeric())).map(str::to_ascii_lowercase).unwrap_or_default()
}

/// Remove a temporary file when the guard goes, also on an error or a cancel (DMS-056).
struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Client {
    /// The archived PDF/A of a document into a private temporary file (DMS-016): the answer is cut at `max_bytes` (curl
    /// refuses a longer one from its announced length and stops reading at the limit), must start with `%PDF-`, and is
    /// written to a name of our own. The original file is never asked for.
    pub(crate) fn download(&self, id: u64, title: &str, max_bytes: u64) -> Result<Blob, Error> {
        let r = self.request("GET", &format!("/api/documents/{id}/download/"), &Body::None, 3, max_bytes)?;
        if !r.body.starts_with(b"%PDF-") {
            return Err(Error::Parse(format!("the file is not a PDF but {}", sniff(&r.body))));
        }
        std::fs::create_dir_all(&self.temp).map_err(|e| Error::Refused(format!("the temporary folder cannot be made: {e}")))?;
        let path = self.temp.join(temp_name("download", "pdf"));
        crate::fsutil::create_new_private(&path, &r.body).map_err(|e| {
            let _ = std::fs::remove_file(&path);
            Error::Refused(format!("the file cannot be saved: {e}"))
        })?;
        Ok(Blob { path, name: vault_name(title), len: r.body.len() as u64, sha256: crate::pdf::tex::archive::sha256_hex(&r.body) })
    }

    /// Upload the file of `file` (a copy the host made): the duplicate check first (DMS-020), then a private copy of its
    /// own is sent (DMS-019), then the task is polled until it ends (DMS-021). The POST is never retried (DMS-022).
    pub(crate) fn upload_file(&self, file: &BlobHandle, meta: &UploadMeta, cancel: &AtomicBool) -> Result<Uploaded, Error> {
        let bytes = crate::limits::read_capped(&file.path, MAX_FILE_BYTES).map_err(|e| Error::Refused(format!("the file cannot be read: {e}")))?;
        if !meta.allow_duplicate {
            if let Some((id, title)) = self.find_by_checksum(&crate::pdf::tex::archive::sha256_hex(&bytes))? {
                return Ok(Uploaded::Duplicate { id, title });
            }
        }
        let ext = plain_ext(&file.path);
        std::fs::create_dir_all(&self.temp).map_err(|e| Error::Refused(format!("the temporary folder cannot be made: {e}")))?;
        let copy = Temp(self.temp.join(temp_name("upload", if ext.is_empty() { "bin" } else { &ext })));
        crate::fsutil::create_new_private(&copy.0, &bytes).map_err(|e| Error::Refused(format!("the file cannot be copied: {e}")))?;
        drop(bytes);
        let fields = form_fields(meta);
        let refs: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let r = self.request("POST", "/api/documents/post_document/", &Body::Form { path: &copy.0, mime: mime_of(&ext), fields: &refs }, 0, MAX_SMALL_JSON)?;
        let task: String = serde_json::from_slice(&r.body).map_err(|_| Error::Parse("the answer to the upload is not a task id".into()))?;
        if task.is_empty() || task.len() > 64 || !task.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
            return Err(Error::Parse("the task id of the upload is not one".into()));
        }
        self.poll_task(&task, cancel).map(|id| Uploaded::Done { id })
    }

    /// Ask for the task until it ends (DMS-021; the status is `success` or `failure` in lower case on 3.5.1 and upper case elsewhere: both are read): 1 s, 2 s, 4 s, 8 s, then 10 s, for 5 minutes in all; `cancel` is looked at
    /// before each ask. The new document's id is the first of `related_document_ids`.
    pub(crate) fn poll_task(&self, task_id: &str, cancel: &AtomicBool) -> Result<u64, Error> {
        let mut waited = 0u64;
        let mut wait = 1u64;
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(Error::Refused("cancelled; the server may still finish the upload".into()));
            }
            let r = self.request("GET", &format!("/api/tasks/?task_id={task_id}"), &Body::None, 3, MAX_SMALL_JSON)?;
            let v: Value = serde_json::from_slice(&r.body).map_err(|_| Error::Parse("not JSON".into()))?;
            let list = v.as_array().or_else(|| v["results"].as_array());
            let task = list.and_then(|l| l.first());
            match task.and_then(|t| t["status"].as_str()).map(str::to_ascii_uppercase).as_deref() {
                Some("SUCCESS") => {
                    let t = task.unwrap_or(&Value::Null);
                    let id = t["related_document_ids"].as_array().and_then(|a| a.first()).and_then(id_of).or_else(|| t["related_document"].as_str().and_then(|s| s.parse::<u64>().ok()).filter(|n| id_of(&Value::from(*n)).is_some()));
                    return id.ok_or_else(|| Error::Parse("the finished task names no document".into()));
                }
                Some("FAILURE" | "REVOKED") => {
                    let why: String = crate::remote_text::plain_name(task.and_then(|t| t["result"].as_str()).unwrap_or("")).chars().take(300).collect();
                    return Err(Error::Refused(if why.is_empty() { "Paperless-ngx could not process the file".into() } else { format!("Paperless-ngx could not process the file: {why}") }));
                }
                // pending, started, or a task the server does not list yet
                _ => {}
            }
            if waited >= POLL_TOTAL_SECS {
                return Err(Error::Refused("Paperless-ngx is still working on the file after 5 minutes; it may finish later".into()));
            }
            self.wait(Duration::from_secs(wait));
            waited += wait;
            wait = (wait * 2).min(POLL_MAX_WAIT);
        }
    }
}

/// The text fields of an upload form.
fn form_fields(meta: &UploadMeta) -> Vec<(&'static str, String)> {
    let mut f = Vec::new();
    if let Some(t) = meta.title.as_deref().map(crate::remote_text::plain_name).filter(|t| !t.is_empty()) {
        f.push(("title", t));
    }
    if let Some(c) = meta.created.as_deref().filter(|c| c.len() == 10 && c.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })) {
        f.push(("created", c.to_string()));
    }
    if let Some(c) = meta.correspondent {
        f.push(("correspondent", c.to_string()));
    }
    if let Some(t) = meta.document_type {
        f.push(("document_type", t.to_string()));
    }
    for t in &meta.tags {
        f.push(("tags", t.to_string()));
    }
    f
}

impl DocumentSource for Client {
    fn remote_search(&self, query: &str, limit: usize) -> Result<Vec<Hit>, Error> {
        self.search(query, limit)
    }

    fn export_blob(&self, id: u64, title: &str) -> Result<Blob, Error> {
        self.download(id, title, MAX_FILE_BYTES)
    }

    fn upload(&self, file: &BlobHandle, meta: &UploadMeta, cancel: &AtomicBool) -> Result<Uploaded, Error> {
        self.upload_file(file, meta, cancel)
    }
}
