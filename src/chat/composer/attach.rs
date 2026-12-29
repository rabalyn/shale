//! A file is attached to a message by a `[[link]]` to it (CHAT-524 to CHAT-527, #847).
//!
//! Pure functions of the text, the vault and the disk; nothing here talks to a server and nothing here asks the person.
//!
//! - [`resolve`]: the `[[links]]` of the box's text that name **exactly one file of the vault** are candidates, the others
//!   are shown as refused and go as plain text of their name (CHAT-524).
//! - [`checked_path`]: the file is reached only through the vault's path type ([`VaultPath`], VAULT-018): no `..`, no
//!   absolute path, no symbolic link out of the vault, nothing hidden (`.shale/`, the credentials folders) (CHAT-527).
//! - [`prepare`]: the file as it is now (size, a hash of its bytes) and, for a note, the personal-data check of #835,
//!   **the same function** the publishing check uses ([`personal_data::scan_files_with`], CHAT-526).
//! - [`read_confirmed`]: the bytes that go out are read **at the moment of sending**, and only when they are the bytes
//!   that were confirmed (the size and the hash are rechecked, CHAT-524).

use super::markdown;
use crate::limits;
use crate::markdown::private_count::{self, PrivateCount};
use crate::personal_data::{self, Finding, Kind, KnownSource, ScanFile};
use crate::vault::{rel_to_string, Lookup, Vault};
use crate::vault_path::VaultPath;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// The most of a note that is read to count the files it links (CHAT-524's "It links to 3 other files").
const COUNT_LINKS_UP_TO: u64 = 1024 * 1024;

/// A file that a link of the box names and that may be attached (CHAT-524).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// its path in the vault, `/` separated: for the dialog and for finding it again, **never** sent
    pub rel: String,
    /// the file's name, the only thing about its place that the event carries (CHAT-527)
    pub name: String,
    /// by the extension and the first bytes of the file, never from a note (CHAT-527)
    pub mime: String,
    pub size: u64,
    /// a note: it is sent as `m.file` with its `.md` bytes as they are on disk, and the personal-data check applies
    pub note: bool,
    /// the files a note links or embeds (they are **not** sent, CHAT-524)
    pub links_out: usize,
}

impl Candidate {
    /// What the chip says of the kind: "note", "picture", "video", "audio" or "file".
    pub fn kind(&self) -> &'static str {
        if self.note {
            "note"
        } else {
            match self.mime.split('/').next().unwrap_or("") {
                "image" => "picture",
                "video" => "video",
                "audio" => "audio",
                _ => "file",
            }
        }
    }
}

/// What one `[[link]]` of the text came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    Attach(Candidate),
    /// not a file that can be attached: `why` is in words, and the link goes as the plain text of its name
    Refused {
        target: String,
        why: String,
    },
}

/// One link of the text, where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub range: Range<usize>,
    pub link: Link,
}

/// The links of a text as they were resolved, and the text they were resolved **for** (a draft that changed since is not
/// attached from: only what was resolved for exactly this text counts).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Links {
    pub text: String,
    pub items: Vec<Resolved>,
}

impl Links {
    /// Every link of `text` refused for the same reason (no vault is open).
    pub fn all_refused(text: &str, why: &str) -> Links {
        Links { text: text.to_string(), items: markdown::link_spans(text).into_iter().filter(|s| !s.embed).map(|s| Resolved { range: s.range, link: Link::Refused { target: s.target, why: why.to_string() } }).collect() }
    }

    /// The candidates, in the order of the text.
    pub fn candidates(&self) -> impl Iterator<Item = &Candidate> {
        self.items.iter().filter_map(|r| match &r.link {
            Link::Attach(c) => Some(c),
            Link::Refused { .. } => None,
        })
    }
}

/// Resolve the `[[links]]` and embeds `![[x]]` of a text against the vault (CHAT-524): a link that names exactly one file of the vault that
/// can be attached is a candidate; every other is refused, with the reason, and goes as text.
pub fn resolve(vault: &Vault, text: &str) -> Links {
    let items = markdown::link_spans(text)
        .into_iter()
        .filter_map(|span| {
            let link = match vault.resolve_exactly(&span.target, None) {
                Lookup::Missing if span.target.is_empty() => Link::Refused { target: span.target, why: "This link names no file. It goes as text.".into() },
                Lookup::Missing => Link::Refused { why: format!("“{}” is no file of this vault. It goes as text.", span.target), target: span.target },
                Lookup::Many(n) => Link::Refused { why: format!("“{}” names {n} files, so Shale does not guess which one. Write the folder too. It goes as text.", span.target), target: span.target },
                Lookup::One(rel) => match candidate(&vault.root, &rel) {
                    Ok(c) => Link::Attach(c),
                    Err(why) => Link::Refused { why: format!("{why} It goes as text."), target: span.target },
                },
            };
            // an embed that is no attachment stays its plain name, with no chip of its own (CHAT-505, #1061)
            (!span.embed || matches!(link, Link::Attach(_))).then_some(Resolved { range: span.range, link })
        })
        .collect();
    Links { text: text.to_string(), items }
}

/// The links of a text as the window resolves them (CHAT-524): against the vault, or, with no vault open, every link refused
/// ("a link is only text"). The one answer for the frame's start (`refresh_links`) and for the box, which resolves the text
/// it just changed before its chips are drawn (CHAT-546).
pub fn resolve_or_refuse(vault: Option<&Vault>, text: &str) -> Links {
    match vault {
        Some(v) => resolve(v, text),
        None => Links::all_refused(text, "No vault is open, so a link is only text."),
    }
}

/// What the `[[` list of a box offers (CHAT-540): a box that takes files offers what a chip would accept; a box that takes no
/// file (a thread's, one with a reply strip or an edit, CHAT-523) offers notes only, to be written as plain links.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    Files,
    Notes,
}

/// Whether the `[[` list may offer the link text `link` (what is between the brackets, CHAT-540). It is the test [`resolve`]
/// makes of a link: it names **exactly one** file of the vault and [`checked_path`] lets it through (no dot folder, no
/// symbolic link on the way, below the vault root), so the list offers nothing that the chip would refuse. A box that takes
/// no file ([`Offer::Notes`]) offers notes only.
pub fn offered(vault: &Vault, link: &str, offer: Offer) -> bool {
    let Lookup::One(rel) = vault.resolve_exactly(&markdown::link_target(link), None) else { return false };
    (offer == Offer::Files || is_note(&rel)) && checked_path(&vault.root, &rel).is_ok()
}

/// The file of the vault that `rel` names, reached through the vault's path type (CHAT-527): the absolute path to read, and
/// its size. Refused, in words: a path that goes out of the vault (`..`, an absolute path), a hidden file or folder
/// (`.shale/`, `.git/`, the credentials folders are dot folders), a symbolic link that leads out, a folder, a missing file.
pub fn checked_path(root: &Path, rel: &Path) -> Result<(PathBuf, u64), String> {
    let inside = VaultPath::new(rel).map_err(|_| "This path leaves the vault.".to_string())?;
    if inside.as_path().as_os_str().is_empty() {
        return Err("This is the vault itself, not a file.".into());
    }
    if inside.as_path().components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) {
        return Err("This file belongs to Shale or to a program (a folder whose name starts with a dot), and is never sent.".into());
    }
    let abs = root.join(inside.as_path());
    // a symbolic link at any component of the path inside the vault, not only at the last one, is refused (SEC-047: a folder
    // that is a link names no file)
    crate::fsutil::ensure_no_links(root, &abs).map_err(|_| "This path goes through a symbolic link, and a link is not followed.".to_string())?;
    let (real_root, real) = (std::fs::canonicalize(root).map_err(|e| format!("The vault could not be read: {e}."))?, std::fs::canonicalize(&abs).map_err(|e| format!("The file could not be read: {e}."))?);
    if !real.starts_with(&real_root) {
        return Err("This is a link that leaves the vault, and a link that leaves the vault is not followed.".into());
    }
    let meta = std::fs::metadata(&real).map_err(|e| format!("The file could not be read: {e}."))?;
    if !meta.is_file() {
        return Err("This is a folder, not a file.".into());
    }
    Ok((real, meta.len()))
}

/// A candidate from a file of the vault (CHAT-524, CHAT-527): its kind by the extension and the first bytes, its size, and
/// for a note how many files it links.
fn candidate(root: &Path, rel: &Path) -> Result<Candidate, String> {
    use std::io::Read;
    let (abs, size) = checked_path(root, rel)?;
    let name = plain_name(&rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let mut head = vec![0u8; 16];
    let n = crate::fsutil::open_read(&abs).and_then(|mut f| f.read(&mut head)).map_err(|e| format!("The file could not be read: {e}."))?;
    head.truncate(n);
    let note = is_note(rel);
    let links_out = if note && size <= COUNT_LINKS_UP_TO { read_within(&abs, COUNT_LINKS_UP_TO).ok().and_then(|b| personal_data::file_text(&rel_to_string(rel), &b).ok()).map_or(0, |t| count_links(&t)) } else { 0 };
    Ok(Candidate { rel: rel_to_string(rel), name: name.clone(), mime: mime_of(&name, &head), size, note, links_out })
}

/// The most that is read of a note, for the personal-data check and for the files it links to be counted (CHAT-526): the cap of
/// the check (`personal_data`'s 4 MB).
pub const NOTE_CAP: u64 = 4 * 1024 * 1024;
/// The cap of a file that is not a note while the server's upload limit is not known: Shale's own ceiling
/// ([`limits::MAX_CHAT_ATTACHMENT_BYTES`], 25 MB), which no server limit lifts.
pub const FALLBACK_CAP: u64 = limits::MAX_CHAT_ATTACHMENT_BYTES;

/// The cap that applies to an attachment: the server's upload limit, but never more than Shale's ceiling of 25 MB.
pub fn effective_cap(server: u64) -> u64 {
    server.min(limits::MAX_CHAT_ATTACHMENT_BYTES)
}

/// Why a file of `size` is refused under the server's limit `server`, in words (CHAT-525, CHAT-527): the server's limit, or, when the
/// server takes more than Shale sends, Shale's ceiling.
pub fn too_big_words(size: u64, server: u64) -> String {
    if server > limits::MAX_CHAT_ATTACHMENT_BYTES {
        format!("The file is {} and Shale sends {} at most.", size_words(size), size_words(limits::MAX_CHAT_ATTACHMENT_BYTES))
    } else {
        format!("The file is {} and the server takes {} at most.", size_words(size), size_words(server))
    }
}

/// Why a file was not read.
#[derive(Debug, PartialEq, Eq)]
pub enum CapError {
    /// it has more than the cap
    Over,
    Io(String),
}

/// Read a file, at most `cap` bytes, **enforced while reading** (SEC-056: [`limits::read_capped`] asks the size first and stops one
/// byte past the cap, so a file that grows while it is read is refused too). The cap is the server's upload limit (or the note's
/// 4 MB), bounded by [`limits::MAX_CHAT_ATTACHMENT_BYTES`] whatever the server says.
pub fn read_within(path: &Path, cap: u64) -> Result<Vec<u8>, CapError> {
    let cap = effective_cap(cap);
    limits::read_capped(path, cap).map_err(|e| if e.kind() == std::io::ErrorKind::InvalidData { CapError::Over } else { CapError::Io(format!("The file could not be read: {e}.")) })
}

/// The name that goes in the event (SEC-042): one line, no control, zero-width or direction character (a file name on a disk can
/// hold a line break or an escape sequence, and a room shows the name); `file` when nothing is left.
pub fn plain_name(name: &str) -> String {
    let one = crate::remote_text::plain_name(name);
    if one.is_empty() {
        "file".to_string()
    } else {
        one
    }
}

fn is_note(rel: &Path) -> bool {
    rel.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"))
}

/// How many links and embeds a note has (`[[x]]`, `![[x]]`, `[t](x.md)` are counted by their brackets, nothing is followed).
fn count_links(text: &str) -> usize {
    text.matches("[[").count()
}

/// The MIME type of a file by what its first bytes say, else by its name's extension, else `application/octet-stream`.
/// Never taken from the text of a note (CHAT-527).
pub fn mime_of(name: &str, head: &[u8]) -> String {
    let by_bytes = if head.starts_with(b"\x89PNG") {
        Some("image/png")
    } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if head.starts_with(b"GIF8") {
        Some("image/gif")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some("image/webp")
    } else if head.starts_with(b"%PDF") {
        Some("application/pdf")
    } else {
        None
    };
    if let Some(m) = by_bytes {
        return m.to_string();
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "md" => "text/markdown",
        "txt" => "text/plain",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "json" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
    .to_string()
}

/// How the personal-data check is told about the vault (CHAT-526).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckEnv {
    /// the vault's folders of personal data (the address books, the Zammad folder): [`crate::publish_rules::rules::private_folders`]
    pub private_folders: Vec<String>,
    /// `chat_archive_folder` below the addons folder (ADDON-039): every note below it is the chat archive
    pub archive_folder: String,
}

/// A file as it is now, for the dialog (CHAT-525, CHAT-526).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    pub size: u64,
    /// a hash of the bytes: the bytes that are sent are the bytes that were confirmed (CHAT-524)
    pub hash: u64,
    /// what #835's check found in a note, in the order of its lines
    pub findings: Vec<Finding>,
    /// why the check step ("open it, then I checked") is needed even without a finding: the chat archive and guarded data
    /// (CHAT-526 b)
    pub guarded: Option<String>,
    /// the text of the file was looked at (a note and other text); a picture or an archive is only checked by where it lies (d)
    pub scanned: bool,
    /// the comments and the person's own versions that the file's bytes hold, counted in **the bytes that are hashed** (a note only, #1482):
    /// they go along with the file, and the dialog says how many (never what they say)
    pub private: PrivateCount,
}

impl Prepared {
    /// The check step is required: there is a finding, or the file is guarded data (CHAT-526 a, b).
    pub fn needs_check(&self) -> bool {
        !self.findings.is_empty() || self.guarded.is_some()
    }
}

/// A hash of bytes (FNV-1a): it tells **another file** from the same one, nothing else.
pub fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

fn below(path: &str, dir: &str) -> bool {
    let dir = dir.trim_matches('/');
    !dir.is_empty() && (path.eq_ignore_ascii_case(dir) || path.len() > dir.len() && path.as_bytes()[dir.len()] == b'/' && path[..dir.len()].eq_ignore_ascii_case(dir))
}

/// Look at a file before the dialog asks (CHAT-525, CHAT-526): read it through the vault's path type, hash it, and for a
/// note run **the personal-data check of #835** ([`personal_data::scan_files_with`], the function that publishing and the push
/// of git sync call) on its text. **Fails closed** (CHAT-526 c): a note that cannot be read, is not text, is too large for the
/// check, or a request to stop, is an error, and an error is not sendable. A decision that #835 remembers is not used here.
///
/// `contacts` are the notes of the open vault, taken by the window: the list of the vault's known contacts is built from them
/// here, on the worker thread, and the names and street addresses in it are findings too, as in publishing and the push of git
/// sync (SITE-100). A list that was cut at its limit is a finding of its own, for every file, so the check step is needed.
pub fn prepare(root: &Path, c: &Candidate, env: &CheckEnv, contacts: KnownSource, cap: u64, cancel: &AtomicBool) -> Result<Prepared, String> {
    // read with a cap, while reading: the server's limit (`cap`), and for a note the 4 MB of the check; as one state of the vault (DATA-041)
    let (on_disk, read) = crate::one_state::read::<_, String>(root, crate::one_state::Side::Window, &|| cancel.load(Ordering::SeqCst), &|| {}, || {
        let (abs, on_disk) = checked_path(root, Path::new(&c.rel))?;
        Ok((on_disk, read_within(&abs, if c.note { cap.min(NOTE_CAP) } else { cap })))
    })?;
    let bytes = match read {
        Ok(b) => b,
        Err(CapError::Over) if c.note => return Err("This note is too large to be checked for personal data, so it is not sent.".into()),
        Err(CapError::Over) => return Err(too_big_words(on_disk, cap)),
        Err(CapError::Io(why)) => return Err(why),
    };
    if cancel.load(Ordering::SeqCst) {
        return Err("The check was stopped.".into());
    }
    // a file that is still an LFS pointer would be sent as a few lines of text named like the picture (SYNC-099)
    if let Some(p) = crate::git::lfs::parse_pointer(&bytes) {
        let name = Path::new(&c.rel).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        return Err(format!("“{name}” is not downloaded ({}): download it in Shale first, so it is not sent as a pointer file", crate::media::download::size_text(p.size)));
    }
    let size = bytes.len() as u64;
    let mut guarded = below(&c.rel, &env.archive_folder).then(|| "it is in the folder of your saved chats".to_string());
    let scanned = personal_data::reads_content(Path::new(&c.rel), size);
    let mut private = PrivateCount::default();
    let file = if scanned {
        // the text as the check reads it everywhere (Windows-1252 too, #1487); the bytes that are sent stay the bytes of the disk
        match personal_data::file_text(&c.rel, &bytes) {
            Ok(text) => {
                // counted in the very bytes that are hashed, so the dialog says what the bytes that go out hold (#1482)
                if c.note {
                    private = private_count::count(&text);
                }
                ScanFile::text(&c.rel, text)
            }
            Err(why) => return Err(format!("This file cannot be read as text ({why}), so it cannot be checked for personal data and is not sent.")),
        }
    } else if c.note {
        return Err("This note is too large to be checked for personal data, so it is not sent.".into());
    } else {
        ScanFile::other(&c.rel, size)
    };
    let known = contacts.read();
    // (a scan that was stopped is no answer, never "nothing found")
    let Some(found) = personal_data::scan_files_with(&[file], &env.private_folders, &known, &mut |_| !cancel.load(Ordering::SeqCst)) else {
        return Err("The check was stopped.".into());
    };
    // what is about the whole check comes first: the dialog lists only the first findings
    let findings: Vec<Finding> = personal_data::list_findings(&known).into_iter().chain(found).collect();
    if guarded.is_none() {
        guarded = findings.iter().find(|f| matches!(f.kind, Kind::ImportedNote | Kind::Attachment | Kind::Contact)).map(|f| format!("it is {}", f.kind.label()));
    }
    Ok(Prepared { size, hash: hash(&bytes), findings, guarded, scanned, private })
}

/// Why the bytes could not be had for sending.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// the file is not the one that was confirmed: its size or its bytes changed since
    Changed,
    Failed(String),
    /// the files of the vault did not come to one state (a sync, a restore, a move, an unfinished pull): ask again later
    Busy(String),
}

/// Read the file **now** and give its bytes only if they are those that were confirmed (CHAT-524): the size is looked at
/// before the bytes are read, and the hash after. The bytes are of one state of the vault (DATA-041).
pub fn read_confirmed(root: &Path, c: &Candidate, confirmed: &Prepared, cap: u64, cancel: &AtomicBool) -> Result<Vec<u8>, ReadError> {
    crate::one_state::read::<_, String>(root, crate::one_state::Side::Window, &|| cancel.load(Ordering::SeqCst), &|| {}, || Ok(read_once(root, c, confirmed, cap, cancel))).map_err(ReadError::Busy)?
}

fn read_once(root: &Path, c: &Candidate, confirmed: &Prepared, cap: u64, cancel: &AtomicBool) -> Result<Vec<u8>, ReadError> {
    let (abs, size) = checked_path(root, Path::new(&c.rel)).map_err(ReadError::Failed)?;
    if size != confirmed.size {
        return Err(ReadError::Changed);
    }
    let bytes = match read_within(&abs, if c.note { cap.min(NOTE_CAP) } else { cap }) {
        Ok(b) => b,
        // more than the cap: it is not the file that was confirmed
        Err(CapError::Over) => return Err(ReadError::Changed),
        Err(CapError::Io(why)) => return Err(ReadError::Failed(why)),
    };
    if cancel.load(Ordering::SeqCst) {
        return Err(ReadError::Failed("It was cancelled.".into()));
    }
    if bytes.len() as u64 != confirmed.size || hash(&bytes) != confirmed.hash {
        return Err(ReadError::Changed);
    }
    Ok(bytes)
}

/// The words of a size: "812 bytes", "3.4 KB", "12.5 MB".
pub fn size_words(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b < KB {
        format!("{bytes} bytes")
    } else if b < KB * KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{:.1} MB", b / (KB * KB))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use test_dir::TestDir;

    fn vault_with(tag: &str, files: &[(&str, &[u8])]) -> (TestDir, Vault) {
        let dir = TestDir::new(tag);
        for (rel, bytes) in files {
            let p = dir.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        }
        let vault = Vault::open(dir.path()).unwrap();
        (dir, vault)
    }

    fn attached(links: &Links, i: usize) -> &Candidate {
        match &links.items[i].link {
            Link::Attach(c) => c,
            other => panic!("link {i} is {other:?}"),
        }
    }

    // spec: CHAT-524
    #[test]
    fn chat_524_a_link_to_one_file_is_a_candidate_and_unresolved_ambiguous_folder_and_outside_links_are_not() {
        let (dir, vault) =
            vault_with("chat524-links", &[("Plan.md", b"# Plan\nsee [[Other]] and ![[Third]]\n"), ("docs/Report.pdf", b"%PDF-1.4 a report"), ("a/Same.txt", b"1"), ("b/Same.txt", b"2"), ("pics/photo.png", b"\x89PNG\r\n\x1a\n...")]);
        std::fs::create_dir_all(dir.path().join("folder")).unwrap();
        let text = "plan [[Plan]], pdf [[docs/Report.pdf|the report]], pic [[photo.png]], gone [[Nothing.pdf]], twice [[Same.txt]], \
                    folder [[folder]], hidden [[.shale/settings.json]], code `[[Plan]]`, empty [[]]";
        let links = resolve(&vault, text);
        assert_eq!(links.text, text, "the links are for exactly this text");
        assert_eq!(links.items.len(), 8, "the code span is no link: {links:?}");
        let plan = attached(&links, 0);
        assert_eq!((plan.rel.as_str(), plan.name.as_str(), plan.mime.as_str(), plan.note, plan.links_out, plan.kind()), ("Plan.md", "Plan.md", "text/markdown", true, 2, "note"));
        let report = attached(&links, 1);
        assert_eq!((report.rel.as_str(), report.name.as_str(), report.mime.as_str(), report.size, report.kind()), ("docs/Report.pdf", "Report.pdf", "application/pdf", 17, "file"));
        let photo = attached(&links, 2);
        assert_eq!((photo.mime.as_str(), photo.kind()), ("image/png", "picture"));
        let why = |i: usize| match &links.items[i].link {
            Link::Refused { why, .. } => why.clone(),
            other => panic!("link {i} is {other:?}"),
        };
        assert!(why(3).contains("no file of this vault"), "{}", why(3));
        assert!(why(4).contains("names 2 files"), "{}", why(4));
        assert!(why(5).contains("no file") || why(5).contains("folder"), "{}", why(5));
        assert!(why(6).contains("no file") || why(6).contains("Shale"), "a hidden folder is never a candidate: {}", why(6));
        assert!(why(7).contains("names no file"), "{}", why(7));
        assert_eq!(links.candidates().count(), 3);
        // where a link is: the span is the whole `[[…]]`
        assert_eq!(&text[links.items[1].range.clone()], "[[docs/Report.pdf|the report]]");
    }

    // spec: CHAT-527, SEC-047
    #[test]
    fn chat_527_a_link_out_of_the_vault_or_into_shale_is_not_a_candidate_and_the_event_has_the_name_only() {
        let outer = TestDir::new("chat527-outside");
        std::fs::write(outer.path().join("secret.txt"), "not yours").unwrap();
        let (dir, _vault) = vault_with("chat527-vault", &[("ok/File.txt", b"fine"), (".shale/settings.json", b"{}"), (".ssh/id", b"key")]);
        let root = dir.path();
        // the path type refuses `..` and an absolute path
        for bad in ["../secret.txt", "ok/../../secret.txt"] {
            assert_eq!(checked_path(root, Path::new(bad)).unwrap_err(), "This path leaves the vault.", "{bad}");
        }
        let absolute = outer.path().join("secret.txt");
        assert!(checked_path(root, &absolute).is_err(), "an absolute path");
        // hidden folders are never sent: Shale's own files and the credentials folders
        for hidden in [".shale/settings.json", ".ssh/id", "ok/.hidden"] {
            assert!(checked_path(root, Path::new(hidden)).unwrap_err().contains("belongs to Shale or to a program"), "{hidden}");
        }
        // a folder is no file, a missing file is an error
        assert!(checked_path(root, Path::new("ok")).unwrap_err().contains("folder"));
        assert!(checked_path(root, Path::new("ok/none.txt")).is_err());
        // what is fine is found, with its size, and its path is below the vault
        let (abs, size) = checked_path(root, Path::new("ok/File.txt")).unwrap();
        assert_eq!(size, 4);
        assert!(abs.starts_with(std::fs::canonicalize(root).unwrap()));
        // a symbolic link that leaves the vault is not followed (OPEN-005)
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outer.path().join("secret.txt"), root.join("ok/leak.txt")).unwrap();
            std::os::unix::fs::symlink(outer.path(), root.join("ok/outdir")).unwrap();
            assert!(checked_path(root, Path::new("ok/leak.txt")).unwrap_err().contains("symbolic link"));
            assert!(checked_path(root, Path::new("ok/outdir/secret.txt")).unwrap_err().contains("symbolic link"), "a folder that is a link too");
            // one that stays inside the vault is refused too (SEC-047): a link anywhere on the path is not followed
            std::os::unix::fs::symlink(root.join("ok/File.txt"), root.join("ok/inside.txt")).unwrap();
            assert!(checked_path(root, Path::new("ok/inside.txt")).unwrap_err().contains("symbolic link"));
        }
        // the candidate carries the file's name and its type, and the type is not taken from a note: a note that says it is
        // a picture is `text/markdown` by its name
        std::fs::write(root.join("fake.md"), "---\nmime: image/png\ntype: image\n---\nbody").unwrap();
        let vault = Vault::open(root).unwrap();
        let links = resolve(&vault, "[[fake]] [[File.txt]]");
        let (fake, file) = (attached(&links, 0), attached(&links, 1));
        assert_eq!((fake.name.as_str(), fake.mime.as_str()), ("fake.md", "text/markdown"));
        assert_eq!((file.name.as_str(), file.rel.as_str()), ("File.txt", "ok/File.txt"), "the name goes in the event, the path only identifies the file here");
        // the content decides over the extension: a PNG called .txt is a picture
        assert_eq!(mime_of("x.txt", b"\x89PNG\r\n"), "image/png");
        assert_eq!(mime_of("x.PDF", b"no"), "application/pdf");
        assert_eq!(mime_of("noext", b""), "application/octet-stream");
    }

    // spec: CHAT-527, SEC-047
    #[test]
    fn chat_527_a_folder_that_is_a_link_to_a_folder_outside_the_vault_is_not_followed_and_a_link_inside_is_not_either() {
        let outer = TestDir::new("chat527-linkdir-out");
        std::fs::create_dir_all(outer.path().join("secrets")).unwrap();
        std::fs::write(outer.path().join("secrets/key.txt"), "not yours").unwrap();
        let (dir, _vault) = vault_with("chat527-linkdir", &[("real/File.txt", b"fine")]);
        let root = dir.path();
        // a symbolic link needs rights on Windows, where the canonical check (`starts_with` the vault) is what refuses a junction; the
        // walk over the components is the Unix and macOS half
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outer.path().join("secrets"), root.join("docs")).unwrap();
            // the link is a folder in the middle of the path, not the last component
            let why = checked_path(root, Path::new("docs/key.txt")).unwrap_err();
            assert!(why.contains("symbolic link"), "{why}");
            // a folder link to a folder inside the vault is refused too
            std::os::unix::fs::symlink(root.join("real"), root.join("alias")).unwrap();
            assert!(checked_path(root, Path::new("alias/File.txt")).unwrap_err().contains("symbolic link"));
            // and a link never becomes a candidate
            let vault = Vault::open(root).unwrap();
            for link in ["[[key.txt]]", "[[docs/key.txt]]", "[[alias/File.txt]]"] {
                assert_eq!(resolve(&vault, link).candidates().count(), 0, "{link}");
            }
        }
        // the real file is fine
        assert!(checked_path(root, Path::new("real/File.txt")).is_ok());
    }

    // spec: CHAT-524, CHAT-527, SEC-056, SEC-059, SEC-042
    #[test]
    fn chat_527_a_file_is_read_with_a_cap_while_reading_and_the_name_is_one_line() {
        let dir = TestDir::new("chat527-cap");
        let big = dir.path().join("big.bin");
        std::fs::write(&big, vec![7u8; 1000]).unwrap();
        assert_eq!(read_within(&big, 1000).unwrap().len(), 1000, "exactly the cap is fine");
        assert_eq!(read_within(&big, 999), Err(CapError::Over));
        assert!(matches!(read_within(&dir.path().join("none"), 10), Err(CapError::Io(_))));
        // a file over the cap is refused by the preparation and by the read, naming both sizes
        let (d, _v) = vault_with("chat527-cap-vault", &[("Big.bin", &[1u8; 2048]), ("Note.md", b"words")]);
        let no = AtomicBool::new(false);
        let c = cand(d.path(), "Big.bin");
        assert_eq!(prepare(d.path(), &c, &env(), KnownSource::empty(), 1024, &no).unwrap_err(), "The file is 2.0 KB and the server takes 1.0 KB at most.");
        // the cap is the server's limit, never more than Shale's 25 MB, and the words name the limit that refuses
        let ceiling = limits::MAX_CHAT_ATTACHMENT_BYTES;
        assert_eq!(ceiling, 25 << 20);
        assert_eq!((effective_cap(1024), effective_cap(ceiling), effective_cap(100 << 20), effective_cap(u64::MAX)), (1024, ceiling, ceiling, ceiling));
        assert_eq!(FALLBACK_CAP, ceiling);
        assert_eq!(too_big_words(40 << 20, 100 << 20), "The file is 40.0 MB and Shale sends 25.0 MB at most.");
        assert_eq!(too_big_words(40 << 20, ceiling), "The file is 40.0 MB and the server takes 25.0 MB at most.");
        assert_eq!(too_big_words(40 << 20, 20 << 20), "The file is 40.0 MB and the server takes 20.0 MB at most.");
        // a sparse file over the ceiling is refused with a server that takes more, without being read
        let sparse = d.path().join("Sparse.bin");
        std::fs::File::create(&sparse).unwrap().set_len(ceiling + 1).unwrap();
        let sp = cand(d.path(), "Sparse.bin");
        assert_eq!(prepare(d.path(), &sp, &env(), KnownSource::empty(), 100 << 20, &no).unwrap_err(), format!("The file is {} and Shale sends 25.0 MB at most.", size_words(ceiling + 1)));
        let ok = prepare(d.path(), &c, &env(), KnownSource::empty(), 4096, &no).unwrap();
        assert_eq!(read_confirmed(d.path(), &c, &ok, 1024, &no), Err(ReadError::Changed), "more than the cap is not the file that was confirmed");
        // a note has the cap of the check, whatever the server takes
        let big_note = vec![b'a'; NOTE_CAP as usize + 1];
        std::fs::write(d.path().join("Note.md"), &big_note).unwrap();
        let n = cand(d.path(), "Note.md");
        assert!(prepare(d.path(), &n, &env(), KnownSource::empty(), u64::MAX, &no).unwrap_err().contains("too large to be checked"));
        // the name that goes in the event is one line without control characters
        assert_eq!(plain_name("plain name.pdf"), "plain name.pdf");
        for name in ["two\nlines\r\u{1b}[31m.txt", "tab\there\u{2028}x", "zero\u{200B}width\u{202E}.txt"] {
            let one = plain_name(name);
            assert!(!one.is_empty() && one.chars().all(|c| !c.is_control() && !matches!(c, '\u{200B}' | '\u{202E}' | '\u{2028}')), "{name:?} -> {one:?}");
        }
        assert_eq!((plain_name(" \n "), plain_name("")), ("file".to_string(), "file".to_string()));
        // the cap is bounded whatever the server says (SEC-059)
        assert_eq!(read_within(&big, u64::MAX).unwrap().len(), 1000);
    }

    // spec: SYNC-099
    #[test]
    fn sync_099_a_file_that_is_an_lfs_pointer_is_not_sent_as_the_picture() {
        let pointer = crate::git::lfs::test_pointer(2_000_000);
        let (d, _v) = vault_with("sync099-chat", &[("Photo.png", pointer.as_bytes()), ("Real.png", b"\x89PNG....")]);
        let no = AtomicBool::new(false);
        let why = prepare(d.path(), &cand(d.path(), "Photo.png"), &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap_err();
        assert!(why.contains("“Photo.png” is not downloaded (2 MB)") && why.contains("download it in Shale first"), "{why}");
        assert!(prepare(d.path(), &cand(d.path(), "Real.png"), &env(), KnownSource::empty(), FALLBACK_CAP, &no).is_ok());
    }

    fn env() -> CheckEnv {
        CheckEnv { private_folders: vec!["Contacts".into()], archive_folder: "Chat".into() }
    }

    fn cand(root: &Path, rel: &str) -> Candidate {
        super::candidate(root, Path::new(rel)).unwrap()
    }

    // spec: CHAT-526
    #[test]
    fn chat_526_a_note_with_a_finding_needs_the_check_step_and_a_clean_one_does_not() {
        let (dir, _v) = vault_with("chat526-findings", &[("Clean.md", b"# Clean\nnothing here\n"), ("Dirty.md", b"mail me at anna.beispiel@example.org\nor call +49 30 1234567\n"), ("pic.png", b"\x89PNG....")]);
        let no = AtomicBool::new(false);
        let clean = prepare(dir.path(), &cand(dir.path(), "Clean.md"), &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap();
        assert!(clean.findings.is_empty() && clean.guarded.is_none() && clean.scanned && !clean.needs_check(), "{clean:?}");
        let dirty = prepare(dir.path(), &cand(dir.path(), "Dirty.md"), &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap();
        assert!(dirty.needs_check() && dirty.findings.iter().any(|f| f.kind == Kind::Email), "{dirty:?}");
        // the same function as publishing: the findings are what `scan_files` gives for the note's text
        let direct = personal_data::scan_files(&[ScanFile::text("Dirty.md", String::from_utf8(std::fs::read(dir.path().join("Dirty.md")).unwrap()).unwrap())], &env().private_folders);
        assert_eq!(dirty.findings, direct);
        // a picture is not scanned by content: no finding, "not checked", and it needs no step where it lies
        let pic = prepare(dir.path(), &cand(dir.path(), "pic.png"), &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap();
        assert!(!pic.scanned && pic.findings.is_empty() && !pic.needs_check());
    }

    // spec: CHAT-526, CHAT-524, CHAT-525, #1487
    #[test]
    fn chat_572_a_windows_1252_note_is_checked_as_text_and_the_bytes_that_go_out_stay_the_disk_bytes() {
        // "Beispielstraße" with the single byte 0xDF of Windows-1252, and a comment with a 0xE4
        let disk: &[u8] = b"Post an Beispielstra\xdfe 12, 12345 Musterstadt\n%%geheim f\xe4llt auf%%\n";
        let (dir, _v) = vault_with("chat571-1252", &[("Brief.md", disk)]);
        let no = AtomicBool::new(false);
        let c = cand(dir.path(), "Brief.md");
        // the break: in `prepare` read the text with `String::from_utf8` again (or lossy): the note is then refused (or the 0xDF is U+FFFD) and the address is not found
        let seen = prepare(dir.path(), &c, &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap();
        assert!(seen.findings.iter().any(|f| f.kind == Kind::Address && f.line == 1), "{seen:?}");
        assert!(seen.needs_check() && seen.scanned);
        assert_eq!(seen.private.comments, 1, "the comment is counted in the decoded text");
        // CHAT-524: the bytes are the disk, the hash is of them
        assert_eq!(seen.hash, hash(disk));
        assert_eq!(read_confirmed(dir.path(), &c, &seen, FALLBACK_CAP, &no).unwrap(), disk);
    }

    // spec: CHAT-526, #1487
    #[test]
    fn chat_572_a_note_that_cannot_be_read_as_text_is_refused_with_the_reason() {
        let utf16 = |text: &str, le: bool, bom: bool| crate::encoding::Charset::encode_utf16(text, le, bom);
        let damaged: &[u8] = b"Gr\xc3\xbc\xc3\x9fe aus K\xc3\xb6ln, ein \xff Byte\n";
        let (dir, _v) = vault_with("chat571-unread", &[("Le.md", &utf16("Beispielstra\u{df}e 12\n", true, true)), ("Be.md", &utf16("Beispielstra\u{df}e 12\n", false, false)), ("Damaged.md", damaged)]);
        let no = AtomicBool::new(false);
        // the break: in `prepare` let an `Err` of `personal_data::file_text` through as an empty text (or read the note lossy): the note is then sent unchecked
        for name in ["Le.md", "Be.md", "Damaged.md"] {
            let why = prepare(dir.path(), &cand(dir.path(), name), &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap_err();
            assert!(why.contains("cannot be read as text") && why.contains("not sent"), "{name}: {why}");
        }
        // the reason of a damaged note names the place
        assert!(prepare(dir.path(), &cand(dir.path(), "Damaged.md"), &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap_err().contains("damaged UTF-8"));
    }

    // spec: CHAT-526, #1487
    #[test]
    fn chat_572_a_valid_utf8_note_with_a_nul_byte_is_refused() {
        // needs `decode_note` to refuse every NUL (#1487, the reader of the vault); `file_text` adds no second check for notes
        let (dir, _v) = vault_with("chat571-nul", &[("Nul.md", b"text with a NUL \0 in it\n")]);
        let why = prepare(dir.path(), &cand(dir.path(), "Nul.md"), &env(), KnownSource::empty(), FALLBACK_CAP, &AtomicBool::new(false)).unwrap_err();
        assert!(why.contains("cannot be read as text"), "{why}");
    }

    // spec: CHAT-524, #1487
    #[test]
    fn chat_572_the_links_of_a_windows_1252_note_are_counted() {
        let (dir, _v) = vault_with("chat571-links", &[("Lies.md", b"Gr\xfc\xdfe [[Other.md]] und [[Two.md]]\n"), ("Other.md", b"x\n"), ("Two.md", b"y\n")]);
        // the break: in `candidate` read the note with `String::from_utf8` again: the note is then counted as having no link
        assert_eq!(cand(dir.path(), "Lies.md").links_out, 2);
    }

    // spec: CHAT-525
    #[test]
    fn chat_525_the_count_of_comments_and_versions_is_of_the_bytes_on_disk_now_and_nothing_is_taken_out() {
        let first = "plain %%SECRET%% and <!-- SECRET -->\n<!-- shale: mine -->\nSECRET\n<!-- /shale: mine -->\n";
        let (dir, _v) = vault_with("chat525-count", &[("Plan.md", first.as_bytes()), ("pic.png", b"\x89PNG %%x%%")]);
        let no = AtomicBool::new(false);
        let c = cand(dir.path(), "Plan.md");
        let seen = prepare(dir.path(), &c, &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap();
        assert_eq!((seen.private.comments, seen.private.versions, seen.private.doubt), (2, 1, None), "{seen:?}");
        assert_eq!(seen.private.words().unwrap(), "This note holds 2 comments and 1 version of your own. They are sent with the file.");
        // the bytes that go out are the file, with every comment and version in them
        assert_eq!(read_confirmed(dir.path(), &c, &seen, FALLBACK_CAP, &no).unwrap(), first.as_bytes());
        // the file changes: the next preparation counts what is on disk now
        std::fs::write(dir.path().join("Plan.md"), "just %%SECRET%%\n").unwrap();
        let again = prepare(dir.path(), &cand(dir.path(), "Plan.md"), &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap();
        assert_eq!((again.private.comments, again.private.versions), (1, 0));
        assert_eq!(again.private.words().unwrap(), "This note holds 1 comment. It is sent with the file.");
        std::fs::write(dir.path().join("Plan.md"), "nothing private\n").unwrap();
        assert_eq!(prepare(dir.path(), &cand(dir.path(), "Plan.md"), &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap().private.words(), None);
        // a file that is no note is not counted
        let pic = prepare(dir.path(), &cand(dir.path(), "pic.png"), &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap();
        assert_eq!(pic.private, PrivateCount::default());
    }

    // spec: CHAT-526
    #[test]
    fn chat_526_an_archive_note_and_a_guarded_note_need_the_check_even_without_a_finding() {
        let (dir, _v) = vault_with(
            "chat526-guarded",
            &[
                ("Chat/ada/Room/2026-11-28.md", b"---\ntype: chat-messages\n---\nhello\n"),
                ("Notes/Looks innocent.md", b"---\ntype: chat-thread\n---\nplain words\n"),
                ("Chat/pic.png", b"\x89PNG..."),
                ("Contacts/Anna.md", b"# Anna\nplain\n"),
                ("Contacts/card.pdf", b"%PDF-1.4"),
            ],
        );
        let no = AtomicBool::new(false);
        let p = |rel: &str| prepare(dir.path(), &cand(dir.path(), rel), &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap();
        // below the archive folder: guarded by its place, whatever it says
        let archive = p("Chat/ada/Room/2026-11-28.md");
        assert!(archive.guarded.as_deref().is_some_and(|g| g.contains("saved chats")) && archive.needs_check(), "{archive:?}");
        // a note of a chat type outside the folder: guarded by its type, which #835 treats as private
        let typed = p("Notes/Looks innocent.md");
        assert!(typed.guarded.is_some() && typed.needs_check(), "{typed:?}");
        // a picture in the archive folder: not scanned, but it lies there
        assert!(p("Chat/pic.png").needs_check());
        // the address books and what lies in them
        assert!(p("Contacts/Anna.md").needs_check() && p("Contacts/card.pdf").needs_check());
    }

    // spec: CHAT-526, DATA-026
    #[test]
    fn data_026_a_note_of_a_chat_type_that_starts_with_a_byte_order_mark_is_guarded() {
        let (dir, _v) = vault_with("chat526-mark", &[("Notes/Marked.md", "\u{feff}---\ntype: chat-thread\n---\nplain words\n".as_bytes())]);
        let no = AtomicBool::new(false);
        // the break: take out BOTH `strip_mark` in `ScanFile::text` and `without_mark` in `note_types::type_value`: each one alone still gives the private type (`ImportedNote`), only both together hide it and nothing is guarded
        let marked = prepare(dir.path(), &cand(dir.path(), "Notes/Marked.md"), &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap();
        assert!(marked.guarded.is_some() && marked.needs_check(), "{marked:?}");
    }

    // spec: CHAT-526
    #[test]
    fn chat_526_without_the_check_a_note_is_not_sendable() {
        let (dir, _v) = vault_with("chat526-closed", &[("Binary.md", &[0xff, 0xfe, 0x00, 0x80]), ("Big.md", b"x"), ("Fine.md", b"words")]);
        let no = AtomicBool::new(false);
        // a note that is not text cannot be checked: an error, which is not sendable
        let why = prepare(dir.path(), &cand(dir.path(), "Binary.md"), &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap_err();
        assert!(why.contains("cannot be checked"), "{why}");
        // a request to stop the check is not "no findings"
        let stop = AtomicBool::new(true);
        assert!(prepare(dir.path(), &cand(dir.path(), "Fine.md"), &env(), KnownSource::empty(), FALLBACK_CAP, &stop).is_err());
        // a note that is too large for the check
        let big = vec![b'a'; 4 * 1024 * 1024 + 1];
        std::fs::write(dir.path().join("Big.md"), &big).unwrap();
        let why = prepare(dir.path(), &cand(dir.path(), "Big.md"), &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap_err();
        assert!(why.contains("too large"), "{why}");
        // a file that is gone since the link was resolved
        std::fs::remove_file(dir.path().join("Fine.md")).unwrap();
        assert!(prepare(dir.path(), &cand_of("Fine.md"), &env(), KnownSource::empty(), FALLBACK_CAP, &no).is_err());
    }

    /// The notes of the vault for the check, with an address book folder `People`.
    fn contacts_of(vault: &Vault) -> KnownSource {
        let book = crate::vault_state::AddressBook { name: "Book".into(), folder: "People".into(), kind: crate::vault_state::BookKind::Own, ..Default::default() };
        KnownSource::of_vault(vault, &crate::vault_state::VaultSettings { address_books: vec![book], ..Default::default() })
    }

    fn known_kinds(p: &Prepared) -> Vec<Kind> {
        p.findings.iter().map(|f| f.kind).filter(|k| *k == Kind::KnownContact).collect()
    }

    // spec: CHAT-526, SITE-100
    #[test]
    fn chat_526_a_note_that_names_a_contact_has_a_finding_and_needs_the_check_step_and_one_that_names_nobody_does_not() {
        let (dir, vault) = vault_with(
            "chat526-contacts",
            &[
                ("People/Anna Schmidt.md", b"---\nname: Anna Schmidt\n---\n"),
                ("Team/Bernd.md", b"---\ntype: person\nname: Bernd Vogelsang\n---\n"),
                ("Plan.md", b"lunch with Anna Schmidt tomorrow\n"),
                ("Call.md", b"Vogelsang, Bernd rang back\n"),
                ("Clean.md", b"lunch with Anna tomorrow, Schmidt is away\n"),
            ],
        );
        let no = AtomicBool::new(false);
        let source = contacts_of(&vault);
        let p = |rel: &str| prepare(dir.path(), &cand(dir.path(), rel), &env(), source.clone(), FALLBACK_CAP, &no).unwrap();
        // a contact of an address book folder, and one of a note of the type person
        let (plan, call) = (p("Plan.md"), p("Call.md"));
        assert_eq!((known_kinds(&plan).len(), known_kinds(&call).len()), (1, 1), "{plan:?} {call:?}");
        assert!(plan.needs_check() && call.needs_check() && plan.guarded.is_none());
        // the two words of a name apart, with other words between them, name nobody
        let clean = p("Clean.md");
        assert!(clean.findings.is_empty() && !clean.needs_check(), "{clean:?}");
    }

    // spec: CHAT-526, SITE-100
    #[test]
    fn chat_526_a_contact_with_an_umlaut_is_found_whatever_the_encoding_of_its_note_and_the_way_the_mark_is_written() {
        // the contact's own note is in Windows-1252 on disk; the vault reads it as the editor does
        let (dir, vault) = vault_with(
            "chat526-umlaut",
            &[
                ("People/Kontakt.md", b"---\nname: J\xfcrgen M\xfcller\n---\nGr\xf6\xdfe \xdcber alles\n"),
                ("Plain.md", "Mail an Jürgen Müller\n".as_bytes()),
                ("Combined.md", "Mail an Ju\u{308}rgen Mu\u{308}ller\n".as_bytes()),
                ("Other.md", "Mail an Jurgen Muller\n".as_bytes()),
            ],
        );
        let no = AtomicBool::new(false);
        let source = contacts_of(&vault);
        let p = |rel: &str| prepare(dir.path(), &cand(dir.path(), rel), &env(), source.clone(), FALLBACK_CAP, &no).unwrap();
        assert_eq!(known_kinds(&p("Plain.md")).len(), 1);
        assert_eq!(known_kinds(&p("Combined.md")).len(), 1, "a letter and a combining mark are the same name");
        assert!(known_kinds(&p("Other.md")).is_empty(), "another name is not found");
    }

    // spec: CHAT-526, CHAT-572, SITE-100, #1498
    #[test]
    fn chat_526_a_note_in_windows_1252_that_names_a_contact_has_the_finding_and_its_bytes_go_out_as_they_are() {
        // the note that is sent is in Windows-1252 itself: 0xFC is the "ü" of the contact's name
        let disk: &[u8] = b"Gr\xfc\xdfe aus K\xf6ln\nMail an J\xfcrgen M\xfcller schreiben\n";
        let other: &[u8] = b"Gr\xfc\xdfe aus K\xf6ln\nMail an J\xf6rgen M\xfcller schreiben\n";
        let contact = "---\nname: Jürgen Müller\n---\n".as_bytes();
        let (dir, vault) = vault_with("chat526-1252", &[("People/Kontakt.md", contact), ("Brief.md", disk), ("Brief.txt", disk), ("Anderer.md", other)]);
        let no = AtomicBool::new(false);
        let source = contacts_of(&vault);
        for rel in ["Brief.md", "Brief.txt"] {
            let c = cand(dir.path(), rel);
            // the break: in `prepare` give the check `String::from_utf8_lossy(&bytes)` instead of the text of `personal_data::file_text`: the "ü" is U+FFFD and the name is not found
            let seen = prepare(dir.path(), &c, &env(), source.clone(), FALLBACK_CAP, &no).unwrap();
            assert!(seen.findings.iter().any(|f| f.kind == Kind::KnownContact && f.line == 2), "{rel}: {seen:?}");
            assert!(seen.needs_check() && seen.scanned);
            // what is confirmed and sent is the disk, byte for byte (CHAT-524)
            assert_eq!(seen.hash, hash(disk));
            assert_eq!(read_confirmed(dir.path(), &c, &seen, FALLBACK_CAP, &no).unwrap(), disk);
        }
        let clean = prepare(dir.path(), &cand(dir.path(), "Anderer.md"), &env(), source, FALLBACK_CAP, &no).unwrap();
        assert!(known_kinds(&clean).is_empty() && !clean.needs_check(), "another name is not found: {clean:?}");
    }

    // spec: CHAT-526, SITE-100
    #[test]
    fn chat_526_a_street_address_of_a_contact_and_a_name_in_the_name_of_a_picture_are_findings() {
        let (dir, vault) = vault_with(
            "chat526-address",
            &[
                ("People/Ada.md", b"---\nname: Ada Lovelace\naddress: Am Wasserturm 7, 12345 Musterstadt\n---\n"),
                ("Meet.md", b"we meet at Am Wasserturm 7 at eight\n"),
                ("Elsewhere.md", b"we meet at the Wasserturm\n"),
                ("pics/Ada Lovelace.png", b"\x89PNG...."),
                ("pics/holiday.png", b"\x89PNG...."),
            ],
        );
        let no = AtomicBool::new(false);
        let source = contacts_of(&vault);
        let p = |rel: &str| prepare(dir.path(), &cand(dir.path(), rel), &env(), source.clone(), FALLBACK_CAP, &no).unwrap();
        assert_eq!(known_kinds(&p("Meet.md")).len(), 1);
        assert!(known_kinds(&p("Elsewhere.md")).is_empty());
        // a picture is not read, but its name is looked at: the name of a contact in it needs the check step
        let named = p("pics/Ada Lovelace.png");
        assert!(!named.scanned && named.needs_check() && known_kinds(&named).len() == 1, "{named:?}");
        let other = p("pics/holiday.png");
        assert!(!other.needs_check(), "{other:?}");
    }

    // spec: CHAT-526, SITE-100
    #[test]
    fn chat_526_a_list_of_contacts_that_was_cut_is_a_finding_for_a_note_and_for_a_picture() {
        let (dir, vault) = vault_with(
            "chat526-cut",
            &[("People/Anna Schmidt.md", b"---\nname: Anna Schmidt\n---\n"), ("People/Bernd Vogel.md", b"---\nname: Bernd Vogel\n---\n"), ("Clean.md", b"nothing\n"), ("Mail.md", b"anna@example.org\n"), ("pic.png", b"\x89PNG....")],
        );
        let no = AtomicBool::new(false);
        // the limit is a parameter of the source: two names are enough to reach it
        let cut = contacts_of(&vault).with_limit(1);
        // (first in the list, also before what is found in the file: the dialog shows only the first findings)
        for rel in ["Clean.md", "Mail.md", "pic.png"] {
            let p = prepare(dir.path(), &cand(dir.path(), rel), &env(), cut.clone(), FALLBACK_CAP, &no).unwrap();
            assert!(p.needs_check() && p.findings.first().is_some_and(|f| f.kind == Kind::Unread && f.path == personal_data::VAULT_WIDE), "{rel}: {p:?}");
        }
        // a list that holds everything adds nothing
        let whole = prepare(dir.path(), &cand(dir.path(), "Clean.md"), &env(), contacts_of(&vault), FALLBACK_CAP, &no).unwrap();
        assert!(!whole.needs_check(), "{whole:?}");
    }

    // spec: CHAT-526, SITE-100, #1544
    #[test]
    fn chat_526_a_contact_note_that_cannot_be_read_is_a_finding_for_a_note_and_for_a_picture() {
        let (dir, vault) = vault_with("chat526-unread", &[("People/Anna Schmidt.md", b"---\nname: Anna Schmidt\n---\nGr\xc3\xbc\xc3\x9fe \xff Byte\n"), ("Clean.md", b"nothing\n"), ("pic.png", b"\x89PNG....")]);
        let no = AtomicBool::new(false);
        // the break: in `prepare` take `list_findings` back to `list_cut_finding` only: a note that cannot be read is said nowhere, and the clean note and the picture go without the check step
        for rel in ["Clean.md", "pic.png"] {
            let p = prepare(dir.path(), &cand(dir.path(), rel), &env(), contacts_of(&vault), FALLBACK_CAP, &no).unwrap();
            let first = p.findings.first();
            assert!(p.needs_check() && first.is_some_and(|f| f.kind == Kind::Unread && f.path == personal_data::VAULT_WIDE && f.id == personal_data::UNREAD_CONTACTS_ID && f.preview.contains("People/Anna Schmidt.md")), "{rel}: {p:?}");
        }
        // a book that can be read adds nothing
        let (dir, vault) = vault_with("chat526-readable", &[("People/Anna Schmidt.md", b"---\nname: Anna Schmidt\n---\n"), ("Clean.md", b"nothing\n")]);
        let whole = prepare(dir.path(), &cand(dir.path(), "Clean.md"), &env(), contacts_of(&vault), FALLBACK_CAP, &no).unwrap();
        assert!(!whole.needs_check(), "{whole:?}");
    }

    fn cand_of(rel: &str) -> Candidate {
        Candidate { rel: rel.into(), name: rel.into(), mime: "text/markdown".into(), size: 5, note: true, links_out: 0 }
    }

    // spec: CHAT-524
    #[test]
    fn chat_524_a_file_that_changed_after_the_confirmation_asks_again() {
        let (dir, _v) = vault_with("chat524-changed", &[("a/Doc.txt", b"first version")]);
        let no = AtomicBool::new(false);
        let c = cand(dir.path(), "a/Doc.txt");
        let seen = prepare(dir.path(), &c, &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap();
        // unchanged: the bytes that were confirmed are the bytes that are read
        assert_eq!(read_confirmed(dir.path(), &c, &seen, FALLBACK_CAP, &no).unwrap(), b"first version");
        // the same size, other bytes: the hash tells
        std::fs::write(dir.path().join("a/Doc.txt"), b"other version").unwrap();
        assert_eq!(read_confirmed(dir.path(), &c, &seen, FALLBACK_CAP, &no), Err(ReadError::Changed));
        // another size
        std::fs::write(dir.path().join("a/Doc.txt"), b"short").unwrap();
        assert_eq!(read_confirmed(dir.path(), &c, &seen, FALLBACK_CAP, &no), Err(ReadError::Changed));
        // gone, or out of the vault now: an error in words, not a change
        std::fs::remove_file(dir.path().join("a/Doc.txt")).unwrap();
        assert!(matches!(read_confirmed(dir.path(), &c, &seen, FALLBACK_CAP, &no), Err(ReadError::Failed(_))));
        assert_eq!(size_words(0), "0 bytes");
        assert_eq!(size_words(2048), "2.0 KB");
        assert_eq!(size_words(5 * 1024 * 1024 + 512 * 1024), "5.5 MB");
    }

    // spec: CHAT-524
    #[test]
    fn chat_524_only_the_linked_file_is_read_never_what_it_links_or_embeds() {
        // the note links a file that cannot be read at all (a folder where a file is named): had Shale tried to read,
        // follow or hash it, the preparation would fail; it only counts the brackets of the note itself
        let (dir, vault) = vault_with("chat524-only", &[("Hub.md", b"[[Leaf]] ![[leaf.png]] [[Missing]] [[Leaf]]"), ("Leaf.md", b"secret leaf"), ("leaf.png", b"\x89PNG....")]);
        let links = resolve(&vault, "[[Hub]]");
        let hub = attached(&links, 0).clone();
        assert_eq!(hub.links_out, 4, "it says how many files the note links, and sends none of them");
        // make the linked files unreadable: nothing changes for the note
        std::fs::remove_file(dir.path().join("Leaf.md")).unwrap();
        std::fs::remove_file(dir.path().join("leaf.png")).unwrap();
        let no = AtomicBool::new(false);
        let prepared = prepare(dir.path(), &hub, &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap();
        assert_eq!(read_confirmed(dir.path(), &hub, &prepared, FALLBACK_CAP, &no).unwrap(), b"[[Leaf]] ![[leaf.png]] [[Missing]] [[Leaf]]");
        // the source of the preparation and the read names no walk over the links or the backlinks
        let code = include_str!("attach.rs");
        let code = &code[..code.find("#[cfg(test)]").unwrap()];
        for word in ["backlinks(", "outside_links(", "links_of(", "resolve_media(", "unlinked_mentions("] {
            assert!(!code.contains(word), "attach.rs must not follow links: {word}");
        }
    }

    // spec: CHAT-524
    #[test]
    fn chat_524_the_links_come_out_of_the_text_that_is_sent() {
        let text = "see [[A.pdf]] and\n[[B.pdf]]\nthen [[Plain]] ok";
        let spans = markdown::link_spans(text);
        assert_eq!(spans.len(), 3);
        let out = markdown::without(text, &[spans[0].range.clone(), spans[1].range.clone()]);
        assert_eq!(out, "see  and\n\nthen [[Plain]] ok");
        assert_eq!(markdown::without("[[A]]", std::slice::from_ref(&(0..5))), "");
        let refused = Links::all_refused("x [[A]] y", "No vault is open.");
        assert_eq!((refused.items.len(), refused.candidates().count()), (1, 0));
    }

    const REPORT: &str = "261202_Post-quantum readiness – status report.pdf";

    // spec: CHAT-524, CHAT-505, #1061
    #[test]
    fn chat_524_an_embed_of_a_pdf_is_a_candidate_and_leaves_the_text() {
        let (_dir, vault) = vault_with("chat524-embed", &[(REPORT, b"%PDF-1.7 report"), ("Plan.md", b"# Plan\n")]);
        let text = format!("see ![[{REPORT}]] here, and ![[Plan]] and `![[Plan]]` and %%![[Plan]]%%");
        let links = resolve(&vault, &text);
        assert_eq!(links.items.len(), 2, "code and a comment are ignored: {links:?}");
        let report = attached(&links, 0);
        assert_eq!((report.mime.as_str(), report.kind(), report.name.as_str()), ("application/pdf", "file", REPORT));
        // the range starts at the `!`: the whole embed leaves the text, no stray `!` stays
        assert_eq!(&text[links.items[0].range.clone()], format!("![[{REPORT}]]"));
        let ranges: Vec<_> = links.items.iter().map(|r| r.range.clone()).collect();
        let sent = markdown::without(&text, &ranges);
        assert_eq!(sent, "see  here, and  and `![[Plan]]` and %%![[Plan]]%%");
        let body = markdown::convert(&sent).unwrap().body;
        assert!(!body.contains(REPORT) && !body.contains("see !"), "{body}");
        // the embedded file's content is not inlined: only its bytes are the attachment, nothing else is read
        assert_eq!(report.size, 15);
    }

    // spec: CHAT-524, CHAT-505, #1061
    #[test]
    fn chat_524_an_embed_that_is_no_candidate_stays_its_plain_name_and_has_no_chip() {
        let (_dir, vault) = vault_with("chat524-embed-plain", &[("a/Same.txt", b"1"), ("b/Same.txt", b"2")]);
        let text = "![[Nothing.pdf]] ![[Same.txt]] ![[.shale/x.json]] ![[]]";
        let links = resolve(&vault, text);
        assert!(links.items.is_empty(), "an embed that is refused is no chip: {links:?}");
        assert_eq!(markdown::convert(text).unwrap().body, "Nothing.pdf Same.txt x.json");
        // with no vault open: the same
        assert!(Links::all_refused(text, "No vault is open.").items.is_empty());
        // a box that takes no file (a thread's, CHAT-523) keeps even a good embed as its plain name
        let (_dir, vault) = vault_with("chat524-embed-thread", &[(REPORT, b"%PDF-1.7 report")]);
        let text = format!("see ![[{REPORT}]]");
        let mut composer = crate::chat::composer::Composer::default();
        let chat = crate::chat::ChatRef { account: "m".into(), room: "!a".into() };
        let boxed = crate::chat::composer::BoxRef::thread(&chat, "$root");
        composer.draft(boxed.clone()).text = text.clone();
        composer.refresh_links(&|t| resolve(&vault, t));
        let taken = composer.take(boxed).unwrap();
        assert_eq!(taken.message.unwrap().body, format!("see {REPORT}"));
        // the room's own box takes the file and leaves only the text
        composer.draft(&chat).text = text;
        composer.refresh_links(&|t| resolve(&vault, t));
        assert_eq!(composer.candidates(&chat).len(), 1);
        let taken = composer.take(&chat).unwrap();
        assert_eq!(taken.message.unwrap().body, "see");
    }

    // spec: CHAT-524, CHAT-570, #1480, #1485
    #[test]
    fn chat_524_a_text_that_is_in_doubt_once_its_files_came_out_sends_nothing_offers_no_file_and_keeps_its_text() {
        let (_dir, vault) = vault_with("chat524-doubt", &[("A.txt", b"alpha")]);
        let mut composer = crate::chat::composer::Composer::default();
        let chat = crate::chat::ChatRef { account: "m".into(), room: "!a".into() };
        // `%[[A.txt]]%` is `%%` once the link has become a file: the text is in doubt, and the file is not offered
        let typed = "%[[A.txt]]%";
        composer.draft(&chat).text = typed.into();
        composer.refresh_links(&|t| resolve(&vault, t));
        assert_eq!(composer.links(&chat).len(), 1, "the link is a chip");
        assert!(composer.held_back(&chat).is_err());
        assert!(composer.candidates(&chat).is_empty());
        assert_eq!(composer.take(&chat), None, "no text and no file leaves");
        assert_eq!(composer.text(&chat), typed, "the box keeps its text");
        // a comment that is closed: the file goes, the comment stays out of the message and in the text that Undo gives back
        composer.draft(&chat).text = "ok %%SECRET%% [[A.txt]]".into();
        composer.refresh_links(&|t| resolve(&vault, t));
        assert_eq!(composer.held_back(&chat), Ok(1));
        assert_eq!(composer.candidates(&chat).len(), 1);
        let taken = composer.take(&chat).expect("taken");
        assert_eq!((taken.message.unwrap().body.as_str(), taken.text.as_str()), ("ok", "ok %%SECRET%%"));
        // a `%%` comment that holds a `<!--` nothing closes inside it (#1485): the text is in doubt, no file is offered, nothing is taken
        let typed = "%% a <!-- b %% SECRET --> [[A.txt]]";
        composer.draft(&chat).text = typed.into();
        composer.refresh_links(&|t| resolve(&vault, t));
        assert!(composer.held_back(&chat).is_err());
        assert!(composer.candidates(&chat).is_empty());
        assert_eq!(composer.take(&chat), None);
        assert_eq!(composer.text(&chat), typed);
        // a link inside a comment is no chip and no file
        composer.draft(&chat).text = "see %%[[A.txt]]%% and <!-- ![[A.txt]] -->".into();
        composer.refresh_links(&|t| resolve(&vault, t));
        assert!(composer.links(&chat).is_empty() && composer.candidates(&chat).is_empty());
    }

    // spec: DATA-041
    // Read without `one_state::read` in `prepare` or in `read_confirmed` and the held file is read.
    #[test]
    fn data_041_a_file_of_a_chat_is_not_read_while_the_files_of_the_vault_are_being_changed() {
        let (dir, _v) = vault_with("data041-chat", &[("a/Doc.txt", b"whole")]);
        let no = AtomicBool::new(false);
        let c = cand(dir.path(), "a/Doc.txt");
        let seen = prepare(dir.path(), &c, &env(), KnownSource::empty(), FALLBACK_CAP, &no).unwrap();
        let tree = crate::git::TreeLock::for_vault(&crate::known_vaults::canonical(dir.path()));
        tree.set_reader_wait(std::time::Duration::from_millis(20));
        let held = tree.try_hold().expect("free");
        assert_eq!(prepare(dir.path(), &c, &env(), KnownSource::empty(), FALLBACK_CAP, &no), Err(crate::one_state::busy_words()));
        assert_eq!(read_confirmed(dir.path(), &c, &seen, FALLBACK_CAP, &no), Err(ReadError::Busy(crate::one_state::busy_words())));
        drop(held);
        assert_eq!(read_confirmed(dir.path(), &c, &seen, FALLBACK_CAP, &no).unwrap(), b"whole");
    }
}
