//! The upload in the window (DMS-048 to DMS-056): which file leaves the vault, what the details dialog collects, the upload as a task
//! of the busy registry and the text that stands in the note afterwards. The window itself is `app/dms_upload.rs`; this file is
//! plain data and text work, tested without a window.

use super::client::{Client, Error, Names};
use super::seam::{BlobHandle, UploadMeta, Uploaded};
use super::transfer::MAX_FILE_BYTES;
use super::upload::{accepted, NOTHING_SENT};
use crate::busy::{Busy, Job, Key};
use crate::secret::Secret;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;

/// The upload of one file as a task of the busy registry (DMS-055).
pub const PAPERLESS_UPLOAD: Key = Key::new("paperless-upload");
/// The lists of the details dialog (correspondents, types, tags, users) as a task.
pub const PAPERLESS_LISTS: Key = Key::new("paperless-lists");

/// How an upload ends: what the server said and the file's checksum (for the record of DMS-052).
pub type Outcome = Result<(Uploaded, String), Error>;

/// The type of a file as the menus ask for it: does Paperless-ngx take a file with this name (DMS-048)?
pub fn offered(rel: &Path) -> bool {
    rel.extension().and_then(|e| e.to_str()).is_some_and(accepted)
}

/// The vault file `rel` as a path to read, or why it is not sent (DMS-048, DMS-056): a plain file of the vault (not a link, not
/// a folder), of a type Paperless takes and within the size limit. Nothing has been sent when this answers.
pub fn check(root: &Path, rel: &Path) -> Result<PathBuf, String> {
    let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if rel.as_os_str().is_empty() || !rel.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
        return Err(format!("“{name}” is not a file of this vault, so it is not sent"));
    }
    match rel.extension().and_then(|e| e.to_str()) {
        None => return Err(format!("“{name}” has no file type, and Paperless-ngx would not know what it is")),
        Some(ext) if !accepted(ext) => return Err(format!("Paperless-ngx takes no “.{ext}” file, so “{name}” is not sent (it takes PDF, pictures, text and Office files)")),
        Some(_) => {}
    }
    let abs = root.join(rel);
    let meta = std::fs::symlink_metadata(&abs).map_err(|e| format!("“{name}” cannot be read: {e}"))?;
    if !meta.is_file() {
        return Err(format!("“{name}” is a link or a folder, not a file of the vault, so it is not sent"));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("“{name}” is bigger than {} MiB, which is the most Shale sends", MAX_FILE_BYTES >> 20));
    }
    Ok(abs)
}

/// The title a quick upload gives: the file's name without its type, as one plain line (DMS-049).
pub fn default_title(rel: &Path) -> String {
    let stem = rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let title = crate::remote_text::plain_name(&stem);
    if title.is_empty() {
        "Document".to_string()
    } else {
        title
    }
}

/// A file of the vault that an upload started from the text of a note names, and the text in the note that stands for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Linked {
    pub rel: PathBuf,
    /// the link (or the selected text) in the note: the Paperless link is put next to it (DMS-052)
    pub text: String,
}

/// The file the link under the cursor names, or else the selection (DMS-048): `sel` is the selection in bytes (an empty range is
/// the cursor). A link to a file outside the vault is refused: only a file of the vault is sent (DMS-056).
pub fn linked(vault: &crate::vault::Vault, note: &str, from: &Path, sel: Range<usize>) -> Result<Linked, String> {
    let at = sel.start.min(note.len());
    if let Some(l) = crate::markdown::find_links(note).into_iter().find(|l| l.range.contains(&at) || (l.range.start >= sel.start && l.range.end <= sel.end && !sel.is_empty())) {
        return match vault.resolve(&l.target, Some(from)) {
            Some(rel) => Ok(Linked { rel, text: note[l.range.clone()].to_string() }),
            None if crate::media::outside::spot(&l.target).is_some() => Err("This link points to a file outside the vault. Copy it into the vault first (Copy into the vault); only a file of the vault is sent".to_string()),
            None => Err(format!("“{}” is not a file of this vault", l.target)),
        };
    }
    let picked = note.get(sel.clone()).map(str::trim).filter(|t| !t.is_empty());
    match picked {
        Some(name) => match vault.resolve(name, Some(from)) {
            Some(rel) => Ok(Linked { rel, text: name.to_string() }),
            None => Err(format!("“{}” is not the name of a file of this vault", name.chars().take(60).collect::<String>())),
        },
        None => Err("Put the cursor on a link to a file, or select its name".to_string()),
    }
}

/// What stands in the note after an upload (DMS-052): the local link and, next to it, the document in Paperless; the local file stays.
pub fn linked_text(local: &str, base: &str, id: u64, title: &str) -> String {
    super::pick::arrived(local, base, id, title)
}

/// The record of an uploaded file, as the one of a download (DMS-042): the file, the new document's id, the server and the checksum.
pub fn origin_of(rel: &Path, base: &str, id: u64, now: i64, sha256: &str) -> super::origin::Origin {
    super::origin::Origin { file: crate::vault::rel_to_string(rel), id, base: base.to_string(), downloaded: now, sha256: sha256.to_string() }
}

/// An upload that has been asked for and waits for its answers (consent, details, the duplicate question).
#[derive(Clone, Debug)]
pub struct Request {
    pub rel: PathBuf,
    pub abs: PathBuf,
    /// the note and the text in it the upload started from, if it did
    pub local: Option<(PathBuf, String)>,
}

/// An upload that runs.
pub struct Running {
    pub request: Request,
    /// the vault it was started in: the record and the note are written only there
    pub vault: PathBuf,
    /// the server's address when it started
    pub base: String,
    /// what the person called it (the link's label, the words of the notice)
    pub title: String,
    pub meta: UploadMeta,
    pub job: Job<Outcome>,
}

/// Start an upload as a task that Cancel stops before the server has the file and between two asks of its task (DMS-055);
/// `None`: this file is being uploaded already.
///
/// The file of the vault `root` is read once, as one state of it (DATA-041): the checksum and the bytes sent are the same.
pub fn start(busy: &Busy, base: &str, token: Secret, root: PathBuf, abs: PathBuf, meta: UploadMeta, notify: impl FnOnce() + Send + 'static) -> Option<Job<Outcome>> {
    let base = base.to_string();
    let key = abs.display().to_string();
    busy.spawn_cancellable(
        PAPERLESS_UPLOAD.with(&key),
        "Uploading the file to Paperless…",
        move |cancel| {
            if cancel.is_cancelled() {
                return Err(Error::Refused(NOTHING_SENT.into()));
            }
            let client = Client::new(&base, token)?;
            let bytes = crate::one_state::read::<_, String>(&root, crate::one_state::Side::Window, &|| cancel.is_cancelled(), &|| {}, || crate::limits::read_capped(&abs, MAX_FILE_BYTES).map_err(|e| format!("the file cannot be read: {e}")))
                .map_err(Error::Refused)?;
            let sha256 = crate::digest::sha256_hex(&bytes);
            client.upload_bytes(&BlobHandle { path: abs }, bytes, &meta, &cancel.flag()).map(|u| (u, sha256))
        },
        notify,
    )
}

/// The names the details dialog picks from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lists {
    pub correspondents: BTreeMap<u64, String>,
    pub document_types: BTreeMap<u64, String>,
    pub tags: BTreeMap<u64, String>,
    /// the users of the server; empty when the token may not list them (the owner is then the server's default)
    pub users: BTreeMap<u64, String>,
}

/// The typed values of the details dialog (DMS-049).
pub struct Form {
    pub title: String,
    /// `YYYY-MM-DD`, or empty for the server's default
    pub created: String,
    pub correspondent: Option<u64>,
    pub document_type: Option<u64>,
    pub tags: BTreeSet<u64>,
    pub owner: Option<u64>,
    /// the lists of the server; none while they are being fetched
    pub lists: Option<Lists>,
    /// why the lists did not come (the upload is still possible with a title and a date)
    pub problem: Option<String>,
    job: Option<Job<Result<Lists, Error>>>,
}

impl Form {
    pub fn new(title: &str) -> Form {
        Form { title: title.to_string(), created: String::new(), correspondent: None, document_type: None, tags: BTreeSet::new(), owner: None, lists: None, problem: None, job: None }
    }

    /// Fetch the lists as a task of the busy registry (the three lists of the details, and the users when the token may see them).
    pub fn fetch_lists(&mut self, busy: &Busy, base: &str, token: Secret, notify: impl FnOnce() + Send + 'static) {
        let base = base.to_string();
        self.job = busy.spawn(
            PAPERLESS_LISTS,
            "Reading the lists of the Paperless server…",
            move || -> Result<Lists, Error> {
                let c = Client::new(&base, token)?;
                Ok(Lists { correspondents: c.names(Names::Correspondents)?, document_types: c.names(Names::DocumentTypes)?, tags: c.names(Names::Tags)?, users: c.names(Names::Users).unwrap_or_default() })
            },
            notify,
        );
        if self.job.is_none() {
            self.problem = Some("The lists are being read already; close this dialog and try again in a moment".into());
        }
    }

    /// Are the lists on their way?
    pub fn loading(&self) -> bool {
        self.job.is_some()
    }

    /// Take in the lists when they have come; true when something changed.
    pub fn poll(&mut self) -> bool {
        let Some(job) = &self.job else { return false };
        let answer = match job.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("The lists stopped without an answer".to_string()),
            Ok(Err(panic)) => Err(panic),
            Ok(Ok(Err(e))) => Err(e.to_string()),
            Ok(Ok(Ok(lists))) => Ok(lists),
        };
        self.job = None;
        match answer {
            Ok(lists) => self.lists = Some(lists),
            Err(why) => self.problem = Some(format!("The lists of the server could not be read ({why}). The upload works with a title and a date only.")),
        }
        true
    }

    /// What the upload sends, or what is wrong with the typed values (DMS-049): only what the person set; the rest is the server's.
    pub fn meta(&self) -> Result<UploadMeta, String> {
        let created = self.created.trim();
        if !created.is_empty() && !is_date(created) {
            return Err("The date must be written YYYY-MM-DD, for example 2026-12-03, or left empty".to_string());
        }
        let title = self.title.trim();
        Ok(UploadMeta {
            title: (!title.is_empty()).then(|| title.to_string()),
            created: (!created.is_empty()).then(|| created.to_string()),
            correspondent: self.correspondent,
            document_type: self.document_type,
            tags: self.tags.iter().copied().collect(),
            owner: self.owner,
            allow_duplicate: false,
        })
    }
}

/// `YYYY-MM-DD` with a month of 1 to 12 and a day of 1 to 31.
fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) {
        return false;
    }
    let (m, d) = (s[5..7].parse::<u32>().unwrap_or(0), s[8..10].parse::<u32>().unwrap_or(0));
    (1..=12).contains(&m) && (1..=31).contains(&d)
}

/// What the dialog asks now.
pub enum Stage {
    /// may a file leave the computer (DMS-054)? `details`: go on to the details dialog after the yes
    Consent { details: bool },
    /// title, date, correspondent, type, tags and owner (DMS-049)
    Details(Box<Form>),
    /// the server has this file already (DMS-050)
    Duplicate { id: u64, title: String, meta: UploadMeta },
}

/// The dialog of an upload: the file and what is asked about it.
pub struct Ask {
    pub request: Request,
    pub stage: Stage,
}

impl Ask {
    /// The title and the date that the person typed in the details dialog, as plain lines: none in another stage, and none while both are as the dialog opened (#1509).
    pub fn typed_details(&self) -> Option<String> {
        let Stage::Details(form) = &self.stage else { return None };
        let changed = form.title != default_title(&self.request.rel) || !form.created.trim().is_empty();
        changed.then(|| format!("Title: {}\nDate: {}\nFile: {}", form.title, form.created, self.request.rel.display()))
    }
}

#[cfg(all(test, unix))]
#[path = "upload_ui_tests.rs"]
mod tests;
