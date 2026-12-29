//! Upload of a document (DMS-019 to DMS-021, DMS-051) and the seam of DMS-002 on the client: a private copy of the file is sent
//! after a checksum duplicate check, and the server's task is polled. The window starts it as a job (`upload_ui`, DMS-055).

use super::client::{id_of, Body, Client, Error};
use super::seam::{BlobHandle, UploadMeta, Uploaded};
use super::transfer::temp_name;
#[cfg(test)]
use super::transfer::MAX_FILE_BYTES;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The biggest JSON answer of the upload and task calls.
const MAX_SMALL_JSON: u64 = 1 << 20;
/// The task poll gives up after this many seconds of waiting (DMS-021).
const POLL_TOTAL_SECS: u64 = 300;
/// The longest wait between two polls, in seconds.
const POLL_MAX_WAIT: u64 = 10;

/// What a cancelled upload says when nothing had gone to the server yet (DMS-055).
pub(crate) const NOTHING_SENT: &str = "cancelled; nothing was sent";
/// How the words of a task that failed begin (DMS-051 tells an Office file by it).
const FAILED: &str = "Paperless-ngx could not process the file";

/// A file type that Paperless-ngx takes (DMS-048): a document, a picture, text or an Office file. The server decides by the bytes
/// anyway; this only keeps a file that could never be a document from leaving the computer.
pub(crate) fn accepted(ext: &str) -> bool {
    mime_of(&ext.to_ascii_lowercase()) != "application/octet-stream"
}

/// An Office file: the server converts it with Tika and Gotenberg, which the opt-in profile of DMS-008 adds (DMS-051).
pub(crate) fn is_office(ext: &str) -> bool {
    matches!(ext.to_ascii_lowercase().as_str(), "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp")
}

/// The words of an Office file the server did not take (DMS-051): what is missing, and that Shale does not convert.
fn office_words() -> Error {
    Error::Refused(
        "Paperless-ngx did not take this Office file. It converts Office files only with Tika and Gotenberg, and one of them seems to be missing on this server. Shale never converts a file itself: export it as a PDF and upload that."
            .into(),
    )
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
    /// Upload `bytes`, the content of the file of `file` as the caller read it (once): the duplicate check first (DMS-020), then a
    /// private copy is sent (DMS-019), then the task is polled until it ends (DMS-021). The POST is never retried (DMS-022).
    pub(crate) fn upload_bytes(&self, file: &BlobHandle, bytes: Vec<u8>, meta: &UploadMeta, cancel: &AtomicBool) -> Result<Uploaded, Error> {
        if cancel.load(Ordering::SeqCst) {
            return Err(Error::Refused(NOTHING_SENT.into()));
        }
        if !meta.allow_duplicate {
            if let Some((id, title)) = self.find_by_checksum(&crate::digest::sha256_hex(&bytes))? {
                return Ok(Uploaded::Duplicate { id, title });
            }
        }
        if cancel.load(Ordering::SeqCst) {
            return Err(Error::Refused(NOTHING_SENT.into()));
        }
        let ext = plain_ext(&file.path);
        let dir = self.temp_dir()?;
        let copy = Temp(dir.join(temp_name("upload", if ext.is_empty() { "bin" } else { &ext })));
        crate::fsutil::create_new_private(&copy.0, &bytes).map_err(|e| Error::Refused(format!("the file cannot be copied: {e}")))?;
        drop(bytes);
        let fields = form_fields(meta);
        let answer = self.request("POST", "/api/documents/post_document/", &Body::Form { path: copy.0.clone(), mime: mime_of(&ext).to_string(), fields }, 0, MAX_SMALL_JSON);
        // a refusal of an Office file is most likely the missing Tika or Gotenberg (DMS-051)
        let r = match answer {
            Err(Error::Status { .. }) if is_office(&ext) => return Err(office_words()),
            other => other?,
        };
        let task: String = serde_json::from_slice(&r.body).map_err(|_| Error::Parse("the answer to the upload is not a task id".into()))?;
        if task.is_empty() || task.len() > 64 || !task.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
            return Err(Error::Parse("the task id of the upload is not one".into()));
        }
        match self.poll_task(&task, cancel) {
            Ok(id) => Ok(Uploaded::Done { id }),
            Err(Error::Refused(m)) if m.starts_with(FAILED) && is_office(&ext) => Err(office_words()),
            Err(e) => Err(e),
        }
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
                    return Err(Error::Refused(if why.is_empty() { FAILED.into() } else { format!("{FAILED}: {why}") }));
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
fn form_fields(meta: &UploadMeta) -> Vec<(String, String)> {
    let mut f = Vec::new();
    if let Some(t) = meta.title.as_deref().map(crate::remote_text::plain_name).filter(|t| !t.is_empty()) {
        f.push(("title".into(), t));
    }
    if let Some(c) = meta.created.as_deref().filter(|c| c.len() == 10 && c.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })) {
        f.push(("created".into(), c.to_string()));
    }
    if let Some(c) = meta.correspondent {
        f.push(("correspondent".into(), c.to_string()));
    }
    if let Some(o) = meta.owner {
        f.push(("owner".into(), o.to_string()));
    }
    if let Some(t) = meta.document_type {
        f.push(("document_type".into(), t.to_string()));
    }
    for t in &meta.tags {
        f.push(("tags".into(), t.to_string()));
    }
    f
}

#[cfg(test)]
impl Client {
    /// Read the file of `file` and upload it ([`Client::upload_bytes`]).
    pub(crate) fn upload_file(&self, file: &BlobHandle, meta: &UploadMeta, cancel: &AtomicBool) -> Result<Uploaded, Error> {
        let bytes = crate::limits::read_capped(&file.path, MAX_FILE_BYTES).map_err(|e| Error::Refused(format!("the file cannot be read: {e}")))?;
        self.upload_bytes(file, bytes, meta, cancel)
    }
}

#[cfg(test)]
impl super::seam::DocumentSource for Client {
    #[cfg(unix)]
    fn remote_search(&self, query: &str, limit: usize) -> Result<Vec<super::seam::Hit>, Error> {
        // the first page is all the source protocol asks for here
        Ok(self.search("", query, 1)?.items.into_iter().take(limit).collect())
    }

    #[cfg(unix)]
    fn export_blob(&self, id: u64, title: &str) -> Result<super::seam::Blob, Error> {
        self.download(id, title, MAX_FILE_BYTES)
    }

    fn upload(&self, file: &BlobHandle, meta: &UploadMeta, cancel: &AtomicBool) -> Result<Uploaded, Error> {
        self.upload_file(file, meta, cancel)
    }
}
