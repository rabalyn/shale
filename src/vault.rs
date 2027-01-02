//! The vault: a folder of markdown notes and drawings, plus an index of links, tasks and tags.

use crate::encoding::Charset;
use crate::fsutil;
use crate::git::TreeGuard;
use crate::markdown::{self, LinkSpan, Task};
use crate::media::outside::{self as media_outside, Library, Outside};
use crate::vault_path::VaultPath;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

mod diagrams;
mod mentions;
mod near;
pub use diagrams::Found;
pub use mentions::MentionSearch;
#[cfg(test)]
pub(crate) use near::GRAPH_TEXT_READS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileKind {
    Note,
    Drawing,
    /// an Obsidian base (`.base`, QUERY-045): read by the scan, shown read-only
    Base,
    /// a text or source code file (`.txt`, `.rs`, `.json`…, VAULT-061): opens in a read-only tab, embeds as code
    Text,
    Other,
}

impl FileKind {
    /// A note or a drawing: what links, backlinks, the graph and the lists of notes are about. A base, a PDF or an image is not.
    pub fn is_note_or_drawing(self) -> bool {
        matches!(self, FileKind::Note | FileKind::Drawing)
    }
}

/// A symbolic link inside the vault (on Windows also a junction): listed by the file tree, never followed (VAULT-008).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LinkEntry {
    /// Path of the link itself, relative to the vault root.
    pub rel: PathBuf,
    /// Where the link points, as it is written in the link (not resolved, not checked); None when it cannot be read.
    pub target: Option<PathBuf>,
}

/// What a link target names, exactly ([`Vault::resolve_exactly`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    Missing,
    One(PathBuf),
    /// the name of this many files (or the alias of this many notes)
    Many(usize),
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    /// Path relative to the vault root, always with '/' separators when displayed.
    pub rel: PathBuf,
    pub kind: FileKind,
    /// What links use to find this file: "Note" for Note.md, "Sketch.excalidraw" for drawings,
    /// the full file name for everything else.
    pub link_name: String,
    pub created: Option<SystemTime>,
    pub modified: Option<SystemTime>,
}

impl FileEntry {
    pub fn display_name(&self) -> String {
        match self.kind {
            FileKind::Note => self.link_name.clone(),
            FileKind::Drawing => crate::drawing::excalidraw_md::drawing_stem(&self.link_name).to_string(),
            FileKind::Base | FileKind::Text | FileKind::Other => self.link_name.clone(),
        }
    }
}

impl FileEntry {
    /// The title line of the file (VAULT-025): its name without `.md` and without a date prefix.
    pub fn title(&self) -> String {
        title_of(&self.display_name()).to_string()
    }
}

/// The length of a date prefix: `YYMMDD_`.
const DATE_PREFIX_LEN: usize = 7;

/// The date prefix a name starts with (`261117_` of `261117_Plan`): exactly six ASCII digits and `_`.
pub fn date_prefix_of(name: &str) -> Option<&str> {
    let b = name.as_bytes();
    (b.len() >= DATE_PREFIX_LEN && b[..6].iter().all(u8::is_ascii_digit) && b[6] == b'_').then(|| &name[..DATE_PREFIX_LEN])
}

/// The title of a note called `name` (VAULT-025): without `.md` and without a leading `YYMMDD_`.
/// `261117_Plan.md` → `Plan`; `12345_Plan` and `1234567_Plan` have none to strip. A name that is
/// only a prefix keeps it.
pub fn title_of(name: &str) -> &str {
    let name = markdown::strip_md_ext(name);
    match date_prefix_of(name) {
        Some(p) if name.len() > p.len() => &name[p.len()..],
        _ => name,
    }
}

/// Today's date prefix for a new note, `YYMMDD_` in local time (CFG-043).
pub fn date_prefix_today() -> String {
    let (y, m, d) = crate::media::local_date();
    format!("{:02}{m:02}{d:02}_", y.rem_euclid(100))
}

/// What a file looked like on disk when it was last read: modification time, size, and (on
/// Unix) the inode and the inode change time. The time alone is not enough: two writes inside
/// one timestamp tick of the file system (coarse on some systems) leave it the same, and an
/// outside change would be missed (DATA-002). An atomic replace gets a new inode, and any write
/// moves the change time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
    #[cfg(unix)]
    ino: u64,
    #[cfg(unix)]
    ctime: (i64, i64),
    /// Windows: the volume and file index (no inode there)
    #[cfg(windows)]
    id: Option<(u32, u64)>,
}

impl FileStamp {
    /// None when the file's metadata cannot be read (then it is always read again).
    pub fn of(path: &Path) -> Option<FileStamp> {
        let m = fs::metadata(path).ok()?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Some(FileStamp {
            modified: m.modified().ok(),
            len: m.len(),
            #[cfg(unix)]
            ino: m.ino(),
            #[cfg(unix)]
            ctime: (m.ctime(), m.ctime_nsec()),
            #[cfg(windows)]
            id: crate::fsutil::file_identity(path),
        })
    }
}

/// One embed `![[…]]` in a note: where it stands in the note's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Embed {
    pub rel: PathBuf,
    /// the line number (from 0) and the byte offset in the line of the embed
    pub line: usize,
    pub col: usize,
    /// the bytes of the embed in the note's text
    pub range: std::ops::Range<usize>,
    /// the line, trimmed
    pub text: String,
    /// the lines of the note's front matter (EDIT-334)
    pub front: usize,
}

#[derive(Clone, Debug, Default)]
pub struct NoteIndex {
    /// The file as it was when `text` was read; None = read it again at the next scan.
    pub mtime: Option<FileStamp>,
    pub text: String,
    /// The revision of the open note's text ([`crate::doc_text::DocText::rev`]) that `text` is a copy of, or 0 (a text that came from the disk or
    /// from any other writer): an edit that says it goes on from that revision is not compared with the copy again (EDIT-291).
    pub synced: u64,
    pub links: Vec<LinkSpan>,
    /// Resolution of each link in `links` (same order).
    pub resolved: Vec<Option<PathBuf>>,
    pub tasks: Vec<Task>,
    pub tags: Vec<String>,
    /// how often each of `tags` is written in the note (front matter included), so that a change of some bytes can add and take away tags
    /// without reading the note again (EDIT-283)
    pub tag_counts: HashMap<String, usize>,
    /// What the front matter says of the note's thread (ADR-0032); read with the links, so the thread
    /// overview and the import never read the texts.
    pub thread: Option<Box<crate::thread::Meta>>,
    /// Why the file could not be read (invalid UTF-8, no permission). `text` is empty then, and
    /// the file is never written (DATA-008).
    pub unreadable: Option<String>,
    /// The stamp of the text that made Shale's own reading of a note's text (its links, tasks, tags, front matter) fail with an error in Shale, when it did
    /// (DATA-034, #1506). `text` is empty and `unreadable` says so then, as for a file that cannot be decoded; the file itself is never touched. The scan does not read
    /// such a file again until its stamp changes, and a write over it is refused ([`Vault::refuse_failed_read`]) unless it is the open note's own save
    /// (which is checked against the file as for any note).
    pub parse_failed: Option<Stamp>,
    /// How the note's file differs from plain UTF-8 (`None`: plain UTF-8): the single-byte set it is in, or the byte order mark it starts with.
    /// `text` is decoded from it (the mark is not in `text`), and every write of the note goes back through it (DATA-008, EDIT-315, ADR-0079).
    pub form: Option<NoteForm>,
}

/// What the scan found in an SVG file: the formula it holds (NAV-075), `None` when it is no formula
/// SVG. Kept for every SVG of the vault, so that a file that is none is not read again until it changes.
#[derive(Clone, Debug, Default)]
pub struct FormulaIndex {
    pub mtime: Option<FileStamp>,
    pub svg: Option<Arc<crate::math::svg::FormulaSvg>>,
}

/// What the scan read of a `.base` file (QUERY-044): its text, kept for every base of the vault.
#[derive(Clone, Debug, Default)]
pub struct BaseIndex {
    pub mtime: Option<FileStamp>,
    pub text: Arc<str>,
    /// why the file was not read (too large, no access); the text is empty then
    pub unreadable: Option<String>,
}

/// A fingerprint of a file's content (length and a 64-bit hash). A buffer remembers the stamp of
/// what it loaded or saved last; a different stamp on disk at save time means another program
/// changed the file (DATA-003). Content, not the modification time, so a sync tool that only
/// touches a file causes no conflict, and a change within the same clock tick is still seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Stamp {
    len: u64,
    hash: u64,
}

impl Stamp {
    pub fn of_bytes(bytes: &[u8]) -> Stamp {
        // FNV-1a, 64 bit
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        Stamp { len: bytes.len() as u64, hash: h }
    }

    pub fn of(text: &str) -> Stamp {
        Stamp::of_bytes(text.as_bytes())
    }

    /// The fingerprint as a short text, to keep it in a file; no character a file name forbids.
    pub(crate) fn token(&self) -> String {
        format!("{}-{:016x}", self.len, self.hash)
    }

    /// What [`Stamp::token`] made.
    pub(crate) fn from_token(token: &str) -> Option<Stamp> {
        let (len, hash) = token.trim().split_once('-')?;
        Some(Stamp { len: len.parse().ok()?, hash: u64::from_str_radix(hash, 16).ok()? })
    }
}

/// What [`settle_hidden`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Settled {
    /// notes and folders that got their old name back after an interrupted case-only rename
    pub renames: usize,
    /// what the person has to be told (a conflict copy that was made)
    pub told: Vec<String>,
    /// case-rename names too young to touch (a rename of another Shale may be running now): a sync waits for them
    pub young: bool,
    /// swap files too young to touch (a save of another Shale may be running now): look again when they are old enough, a sync need not wait
    pub young_swaps: bool,
    /// old hidden names that could not be settled: a sync must not go on while this is not empty, because a note under a hidden name is
    /// left out of a commit and looks deleted
    pub stuck: Vec<PathBuf>,
    /// folders that could not be read (a `lost+found`): a sync stops only if git tracks something below one
    pub unreadable: Vec<PathBuf>,
}

/// Settle what interrupted renames and saves left under hidden names (DATA-013, DATA-022): a note under a `.shale-case-*` name gets its name
/// back; when the name is taken meanwhile, same bytes means the hidden file is removed, other bytes become a conflict copy (a folder gets a
/// free visible name) and the person is told; a hidden swap file that equals the file it belongs to is removed, any other is kept as a
/// conflict copy next to that file and removed, and the person is told. Only names that are old enough are touched (`now` is the time of
/// the check). What cannot be settled stays where it is and is in `stuck`. `tree` is the held lock of this vault.
pub fn settle_hidden(tree: &TreeGuard, root: &Path, now: SystemTime) -> Settled {
    let mut out = Settled::default();
    if let Err(e) = tree.covers(root) {
        out.told.push(e.to_string());
        return out;
    }
    let rec = shale_fsio::recover_interrupted_renames(root, now, shale_fsio::STRANDED_MIN_AGE);
    out.renames = rec.given_back;
    out.young = rec.running > 0;
    out.stuck.extend(rec.stuck);
    out.unreadable.extend(rec.unreadable);
    for t in &rec.taken {
        settle_taken(root, t, &mut out);
    }
    let swaps = shale_fsio::stranded_swaps(root, now, shale_fsio::STRANDED_MIN_AGE);
    out.young_swaps = swaps.young > 0;
    // the conflict copies made for each note, to tell the person once per note (a share that left 39 swap files tells it once, not 39 times, #1421)
    let mut kept: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for s in swaps.ready {
        // below a drive that is away nothing is removed or renamed: what lies there is looked at when it is back (DATA-064)
        if crate::git::drives::refuse_write(root, &s.swap).is_err() {
            continue;
        }
        let bytes = fsutil::read(&s.swap).ok();
        // nothing in it: no text can be lost by removing it (the placeholder a file system without a rename that never replaces makes, #1421)
        if bytes.as_ref().is_some_and(|b| b.is_empty()) && fs::remove_file(&s.swap).is_ok() {
            continue;
        }
        // the same bytes as the file it belongs to: nothing to keep (a swap file that cannot be read is not compared, only kept)
        let same = bytes.as_ref().is_some_and(|bytes| s.target.as_ref().and_then(|t| fsutil::read(t).ok()).is_some_and(|t| &t == bytes));
        if same && fs::remove_file(&s.swap).is_ok() {
            continue;
        }
        let place = s.target.clone().unwrap_or_else(|| s.swap.with_file_name(&s.name));
        let Ok(rel) = place.strip_prefix(root) else { continue };
        match keep_as_conflict(root, rel, &s.swap) {
            Ok(copy) => match kept.iter_mut().find(|(r, _)| r == rel) {
                Some((_, copies)) => copies.push(copy),
                None => kept.push((rel.to_path_buf(), vec![copy])),
            },
            Err(e) => out.told.push(format!("A save of “{}” was interrupted and its text could not be moved: it is kept as “{}” ({e}).", rel.display(), s.swap.display())),
        }
    }
    for (rel, copies) in kept {
        out.told.push(match copies.as_slice() {
            [copy] => format!("A save of “{}” was interrupted. The text that was left is kept as “{}”.", rel.display(), copy.display()),
            [first, more @ ..] => format!("{} saves of “{}” were interrupted. The texts that were left are kept as “{}” and {} more conflict copies next to it.", copies.len(), rel.display(), first.display(), more.len()),
            [] => continue,
        });
    }
    out
}

/// Move the hidden file `hidden` to the conflict copy name of `rel` (a free name, as [`write_conflict_copy`] finds one) in one rename that never
/// replaces: no second copy when something fails, it works for a file that cannot be read, and the file keeps its permissions. A name that
/// is taken meanwhile is tried again with the next one.
fn keep_as_conflict(root: &Path, rel: &Path, hidden: &Path) -> io::Result<PathBuf> {
    let stamp = crate::git::stamp_now();
    let mut tried: Vec<PathBuf> = Vec::new();
    loop {
        let copy = crate::git::conflict_name(rel, &stamp, |p| fs::symlink_metadata(root.join(p)).is_ok() || tried.contains(&p.to_path_buf()));
        match fsutil::rename_noreplace(hidden, &root.join(&copy)) {
            Ok(()) => return Ok(copy),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => tried.push(copy),
            Err(e) => return Err(e),
        }
    }
}

/// A note or folder under a hidden `.shale-case-*` name whose old name is taken: see [`settle_hidden`].
fn settle_taken(root: &Path, t: &shale_fsio::Taken, out: &mut Settled) {
    let (Ok(rel), Ok(meta)) = (t.wanted.strip_prefix(root), fs::symlink_metadata(&t.hidden)) else {
        out.stuck.push(t.hidden.clone());
        return;
    };
    let kept = if meta.is_file() {
        // the same bytes: nothing to keep (a file that cannot be read is not compared, only kept)
        let same = fsutil::read(&t.hidden).ok().is_some_and(|mine| fsutil::read(&t.wanted).is_ok_and(|theirs| theirs == mine));
        if same && fs::remove_file(&t.hidden).is_ok() {
            return;
        }
        keep_as_conflict(root, rel, &t.hidden).ok()
    } else if meta.is_dir() {
        let copy = crate::git::conflict_name(rel, &crate::git::stamp_now(), |p| fs::symlink_metadata(root.join(p)).is_ok());
        fsutil::rename_noreplace(&t.hidden, &root.join(&copy)).ok().map(|_| copy)
    } else {
        None
    };
    match kept {
        Some(copy) => out.told.push(format!("“{}” was left half renamed and its name is taken. It is kept as “{}”.", rel.display(), copy.display())),
        None => out.stuck.push(t.hidden.clone()),
    }
}

/// The result of [`Vault::save_checked`].
#[derive(Debug)]
pub enum Saved {
    /// The file now holds the text (or already did).
    Written(Stamp),
    /// The file had been changed by another program. The buffer's text is in `copy`; the other
    /// program's version stays at the path and is `theirs` (`Err` with the reason when it is not
    /// readable text).
    Conflict { copy: PathBuf, theirs: Result<String, String> },
}

/// The bytes of the byte order mark (U+FEFF) that some programs put in front of a UTF-8 text.
const UTF8_MARK: [u8; 3] = [0xEF, 0xBB, 0xBF];

/// Take one leading byte order mark off `text`; whether there was one. The only place that moves the bytes of a text for it (the text shifts by three bytes, once).
pub fn strip_mark(text: &mut String) -> bool {
    let marked = text.starts_with('\u{feff}');
    if marked {
        text.drain(..UTF8_MARK.len());
    }
    marked
}

/// `text` without one leading byte order mark: for the first bytes of a note that were read as a prefix (a head read for its front matter), which no
/// [`decode_note`] reads.
pub fn without_mark(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// The UTF-8 text of `bytes` without one leading byte order mark, and whether there was one; `None` when the bytes are not UTF-8.
pub fn split_mark(bytes: &[u8]) -> Option<(bool, &str)> {
    let text = std::str::from_utf8(bytes).ok()?;
    let rest = without_mark(text);
    Some((rest.len() != text.len(), rest))
}

/// How the file of a note differs from plain UTF-8 text (DATA-008, EDIT-315, ADR-0079); a note in plain UTF-8 has no form (`None`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteForm {
    /// UTF-8 that starts with one byte order mark. The note's text does not hold the mark (so the first line of a note with properties is `---`
    /// for every reader), and every write of the note puts it back (#1479).
    Utf8Mark,
    /// Bytes in the single-byte set that fits them (`Charset::detect_single`).
    Single(Charset),
}

impl NoteForm {
    /// The single-byte set of the form, `None` for the mark.
    pub fn single(self) -> Option<Charset> {
        match self {
            NoteForm::Single(set) => Some(set),
            NoteForm::Utf8Mark => None,
        }
    }
}

/// The reason a note is refused when its bytes are UTF-16 (with NUL bytes, with or without a mark), `None` otherwise: the one place that asks this
/// question for a note (the scan, the imports, #1487).
pub(crate) fn utf16_reason(bytes: &[u8]) -> Option<&'static str> {
    if !bytes.contains(&0) {
        return None;
    }
    matches!(Charset::detect(bytes), Some(Charset::Utf16Le | Charset::Utf16Be)).then_some("it is UTF-16, which Shale does not read as a note")
}

/// The words for a person why `bytes` hold a NUL byte, and where; `None` when they hold none. One search over the bytes with no copy (`contains(&0)`
/// on bytes is `memchr` in the standard library), so a note without a NUL pays nothing noticeable; the line is counted, and the set looked at, only
/// for a note that is refused (#1487).
fn nul_reason(bytes: &[u8]) -> Option<String> {
    // one search with no copy; only a note that is refused is looked at further
    if !bytes.contains(&0) {
        return None;
    }
    let at = bytes.iter().position(|b| *b == 0)?;
    // UTF-16 with ASCII text is valid UTF-8 with a NUL after every letter: the person is told what the file is, not a place in it
    if let Some(why) = utf16_reason(bytes) {
        return Some(why.to_string());
    }
    let line = bytes[..at].iter().filter(|b| **b == b'\n').count() + 1;
    Some(format!("it has a NUL character in line {line}"))
}

/// The text of the bytes of a note (DATA-008, EDIT-315, ADR-0079, #1487): UTF-8 as it is, with one leading byte order mark taken off (the form says it was
/// there, [`NoteForm::Utf8Mark`]); bytes that are not UTF-8 as the single-byte set that fits them (`Charset::detect_single`), which is then the
/// note's encoding. Not read: a NUL byte anywhere (UTF-16 without a mark is valid UTF-8 with NUL bytes, so this is checked before the UTF-8 early
/// return and the reason says where the NUL is, or that the file is UTF-16), UTF-16 and UTF-32 with a mark, a file over 2 MiB that is not UTF-8, and
/// control or invisible characters in what the set makes of the bytes. The check for a NUL is one pass over the bytes without a copy.
pub fn decode_note(bytes: Vec<u8>) -> Result<(String, Option<NoteForm>), String> {
    use crate::text_view::file::{is_inert_char, MAX_BYTES};
    if let Some(why) = nul_reason(&bytes) {
        return Err(why);
    }
    // UTF-8 costs nothing more than the check: the bytes become the text, with no copy and no detection (a mark moves the text by three bytes, once)
    let bytes = match String::from_utf8(bytes) {
        Ok(mut text) => {
            let marked = strip_mark(&mut text);
            return Ok((text, marked.then_some(NoteForm::Utf8Mark)));
        }
        Err(e) => e.into_bytes(),
    };
    let bytes = &bytes[..];
    let binary = bytes.len() > MAX_BYTES || bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]);
    if binary {
        return Err("not valid UTF-8 text".to_string());
    }
    // a few bad bytes in a UTF-8 text: damaged, never read as another encoding (the umlauts would turn into “Ã¤”)
    if let Some(at) = Charset::damaged_utf8(bytes) {
        return Err(format!("damaged UTF-8 (byte {at})"));
    }
    let set = Charset::detect_single(bytes);
    let text = set.decode_single(bytes);
    if text.chars().any(|c| c != '\r' && is_inert_char(c)) {
        return Err("not valid UTF-8 text".to_string());
    }
    Ok((text, Some(NoteForm::Single(set))))
}

/// The line (from 1) of the first NUL character in `text`, `None` when it has none; for text that is about to be written as a note.
fn nul_line(text: &str) -> Option<usize> {
    if !text.as_bytes().contains(&0) {
        return None;
    }
    let at = text.as_bytes().iter().position(|b| *b == 0)?;
    Some(text.as_bytes()[..at].iter().filter(|b| **b == b'\n').count() + 1)
}

/// The refusal to write `text` as the text of a note when it holds a NUL character (#1487): the error names the line. Shale never writes a file
/// that its own reader ([`decode_note`]) would not read as a note; entry points replace a NUL by U+FFFD ([`crate::remote_text::replace_nul`]) so that this stays a
/// backstop. Recovery copies, the trash and the sides of a merge are bytes that are copied, not texts, and never pass here.
pub fn check_note_text(text: &str) -> io::Result<()> {
    match nul_line(text) {
        Some(line) => Err(io::Error::new(io::ErrorKind::InvalidData, format!("it has a NUL character in line {line}, which Shale does not write into a note"))),
        None => Ok(()),
    }
}

/// The text of a version or file of the vault in the way its kind is read (the history, EDIT-315): a note as [`decode_note`], a text file as the
/// text tab reads it (its encoding, line ends and mark taken off), anything else as UTF-8. The reason when it cannot be read.
pub fn decode_file_text(path: &Path, bytes: Vec<u8>) -> Result<String, String> {
    match kind_of(path) {
        FileKind::Note => decode_note(bytes).map(|(text, _)| text),
        FileKind::Text => crate::text_view::edit::TextDoc::parse(&bytes, None).map(|doc| doc.text),
        _ => String::from_utf8(bytes).map_err(|_| "it is not text".to_string()),
    }
}

/// The reason a note file of the scan cannot be read, without the place of the file (the screen names the note); the text and form when it can.
pub(crate) fn scan_note_file(abs: &Path) -> Result<(String, Option<NoteForm>), String> {
    let bytes = fsutil::read(abs).map_err(|e| {
        let said = e.to_string();
        said.strip_prefix(&format!("{}: ", abs.display())).map(str::to_string).unwrap_or(said)
    })?;
    decode_note(bytes)
}

/// A note file as text, and its form when it is not plain UTF-8 (see [`decode_note`]); the error says which file.
pub fn read_note_file(abs: &Path) -> io::Result<(String, Option<NoteForm>)> {
    let bytes = fsutil::read(abs)?;
    decode_note(bytes).map_err(|why| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {why}", abs.display())))
}

/// A note file as it was read: its bytes, exactly as they were on disk, and the text and form they decode to ([`read_note_bytes`]).
pub struct NoteRead {
    /// the file's bytes, never re-encoded text: what a checked replace compares with the file (EDIT-315, #1430)
    pub bytes: Vec<u8>,
    pub text: String,
    pub form: Option<NoteForm>,
}

/// [`read_note_file`] that keeps the bytes that were read: for a write that replaces the note only if it still holds these bytes
/// ([`replace_note_file`]). The error says which file.
pub fn read_note_bytes(abs: &Path) -> io::Result<NoteRead> {
    let bytes = fsutil::read(abs)?;
    let (text, form) = decode_note(bytes.clone()).map_err(|why| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {why}", abs.display())))?;
    Ok(NoteRead { bytes, text, form })
}

/// Could the file with these `bytes` hold the text `needle`? True when the bytes hold it as UTF-8 (which also covers a single-byte file, for an ASCII needle), or as UTF-16 in either byte
/// order, **whatever the start of the file says** (a mark or none). For a file that [`decode_note`] cannot read (it refuses UTF-16 with and without a mark): whether it may hold a block id or a
/// name, so that it is said and not passed over (CHAT-577). A false hit is practically impossible and only stops a purge.
pub fn bytes_may_hold(bytes: &[u8], needle: &str) -> bool {
    let has = |hay: &[u8], n: &[u8]| !n.is_empty() && hay.windows(n.len()).any(|w| w == n);
    let wide = |f: fn(u16) -> [u8; 2]| needle.encode_utf16().flat_map(f).collect::<Vec<u8>>();
    has(bytes, needle.as_bytes()) || has(bytes, &wide(u16::to_le_bytes)) || has(bytes, &wide(u16::to_be_bytes))
}

/// The text of the bytes `b` of a file on disk that a save looks at, `None` when they are no text: a single-byte set decoded (`single`); UTF-8 as it
/// is, and for a note (`is_note`) without the byte order mark, which is no part of its text (#1479).
fn disk_note_text(b: &[u8], single: Option<Charset>, is_note: bool) -> Option<std::borrow::Cow<'_, str>> {
    // the same answer as [`decode_note`]: a note with a NUL is no text (UTF-16 without a mark is valid UTF-8 with NULs), so a save over it is a conflict
    // and the file is never touched (#1487)
    if is_note && b.contains(&0) {
        return None;
    }
    if let Some(set) = single {
        return Some(std::borrow::Cow::Owned(set.decode_single(b)));
    }
    let (_, text) = if is_note { split_mark(b)? } else { (false, std::str::from_utf8(b).ok()?) };
    Some(std::borrow::Cow::Borrowed(text))
}

/// Why the other program's version `bytes` of `rel` is not text, for a conflict: the reason of the reader, without a path ([`decode_note`] for a note).
fn unreadable_reason(rel: &Path, bytes: &[u8]) -> String {
    match kind_of(rel) {
        FileKind::Note => decode_note(bytes.to_vec()).err().unwrap_or_else(|| "it is not readable text".to_string()),
        _ => "it is not readable text".to_string(),
    }
}

/// The bytes of what [`Vault::save_checked`] writes: a note as [`encode_note`] (checked for a NUL, #1487), any other file (a drawing) as its text is.
fn encode_saved(is_note: bool, text: &str, form: Option<NoteForm>) -> io::Result<std::borrow::Cow<'_, [u8]>> {
    if is_note {
        encode_note(text, form)
    } else {
        Ok(std::borrow::Cow::Borrowed(text.as_bytes()))
    }
}

/// The form a save gives the file of a note (#1479): a single-byte set stays what the index says; otherwise **the mark on the disk at this moment
/// decides**, so a program that only added or took off the mark is neither a conflict nor undone; a file that is not there takes the form of the index.
fn write_form(indexed: Option<NoteForm>, disk: Option<&[u8]>) -> Option<NoteForm> {
    match (indexed, disk) {
        (Some(set @ NoteForm::Single(_)), _) => Some(set),
        (_, Some(bytes)) => bytes.starts_with(&UTF8_MARK).then_some(NoteForm::Utf8Mark),
        (form, None) => form,
    }
}

/// The bytes of the note text `text` in the note's form: a character that the encoding cannot hold fails the write, naming it and its line,
/// so a file is never written with two encodings (EDIT-315); the mark of [`NoteForm::Utf8Mark`] is written in front of the text.
pub fn encode_note(text: &str, form: Option<NoteForm>) -> io::Result<std::borrow::Cow<'_, [u8]>> {
    // never a note that Shale itself would not read again (#1487)
    check_note_text(text)?;
    let set = match form {
        // UTF-8: the text's own bytes, no encode pass and no buffer
        None => return Ok(std::borrow::Cow::Borrowed(text.as_bytes())),
        Some(NoteForm::Utf8Mark) => return Ok(std::borrow::Cow::Owned([&UTF8_MARK[..], text.as_bytes()].concat())),
        Some(NoteForm::Single(set)) => set,
    };
    set.encode_single(text).map(std::borrow::Cow::Owned).map_err(|c| {
        let line = text[..text.find(c).unwrap_or(0)].matches('\n').count() + 1;
        io::Error::new(io::ErrorKind::InvalidData, format!("“{c}” (line {line}) is not in {}", set.name()))
    })
}

// Every writer of an existing note goes through here (`Vault::save_checked`, `edit_note`, `write_rewrite`, `convert_note_to_utf8`, `replace_note_file`) or fails on a note that
// is not UTF-8; audited in #1320 (every non-test call of `write_atomic*`, `fs::write`, `File::create`, `OpenOptions` and `create_new*` in `src/` and `crates/`):
// - through the chokepoint: editor save, autosave, stamps, task and property edits, link rewrites on rename and move, refactors (`vault.rs`), and the update
//   of the groups of an address book (`app/group_update.rs`, rerouted in #1320); since #1430 `edit_note`, `write_rewrite`, `convert_note_to_utf8` and that
//   update replace the note only if it still holds the bytes that were read (`replace_note_file`, `fsutil::replace_existing_if_unchanged_in`): an edit that
//   another program saved meanwhile is kept, and a note deleted meanwhile is not made again; since #1432 the same holds for every other place that reads
//   a file and writes it back changed, through the byte core `replace_file_bytes`: the files of a merge conflict (`gitsync/cycle.rs`), the files with
//   conflict markers that a pull shelved (`git/incoming.rs`), the contacts run (`contacts/engine.rs`), the layout note (`addons/layout_note/write.rs`),
//   canvases and drawings (`rewrite_canvas`, `rewrite_drawing`), the scrub of purged text (`git/purge.rs`) and the after-create properties
//   (`sinks/new_note.rs`) and the scrub of the copies in the trash (`chat/archive/purge.rs`, #1479); a writer of a note compares with the bytes it read and writes
//   `encode_note(text, form)` with the form of that read, so a byte order mark or an encoding stays (#1479); since #1433 the same holds for the other files that are read
//   and written back (`write_file_bytes` for a file that was not there): local calendar files (`calendar/store.rs`), the vault settings (`vault_state.rs`), the formula SVG
//   after a rename (`follow_formulas`) and in the formula dialog (`formula_builder/open.rs`, no retry), the repeated import (`import/save_again.rs`), `.gitignore` and its
//   raw editor (`git/ignore.rs`), `.gitattributes` (`git/lfs.rs`), the template sets (`pdf/tex/sets.rs`), the origin record (`dms/origin.rs`), the trash manifest
//   (`trash.rs`), the board notice (`board/file_notice.rs`) and `known_hosts` (`git/host/hostkey.rs`); the state of a sink (`sinks/writeback.rs`, a conflict copy first), its status (read, merged and replaced as one checked step), the details of the setup (only the fields
//   that were touched) and the graph views (`graph/views.rs`, a conflict copy first, a newer Shale's file never written); left on purpose: `import/tagwords.rs` (learned anew, derives nothing from the file), `autostart.rs` (Shale's own entry, written on the
//   person's click), the site export, caches and other data of Shale's own;
// - read with `read_to_string`, so a non-UTF-8 note fails before anything is written (safe): the add-on migrations that read notes as text;
// - bytes copied as they are, never re-encoded: git merge and conflict copies (`gitsync/cycle.rs`), `addons/migrate_*` (files moved), history restore of a
//   deleted note (the blob's own bytes, a new file at a free name), the trash;
// - history (SYNC-038 to SYNC-043): a version is read as bytes and decoded by `decode_note`, damaged UTF-8 included, in the panel, the comparison, the
//   copy and the restore of an older version (which goes through `save_note` or `save_checked`, so the note keeps its encoding); a version that cannot be
//   decoded is not shown or restored as text;
// - new files only (`create_new*`): note creation, templates, imports, the clipper, recovery, add-on and chat archives; and files that are no notes (state,
//   settings, manifests, pictures, exports).
/// How many times a change of a note that is not open reads it and applies the change again when another program saved it between the read and
/// the replace (`Vault::edit_note`, the update of the groups of an address book, #1430; and every place of #1432 that uses [`replace_file_bytes`]); then it
/// is reported.
pub const NOTE_TRIES: usize = 3;

/// The result of [`replace_note_file`].
#[derive(Debug, PartialEq, Eq)]
pub enum NoteWrite {
    /// The note held the bytes that were read; it holds the new text now.
    Written,
    /// Another program changed the note after it was read: its version is at the path (or, when a third version came out of the exchange,
    /// kept as a conflict copy next to it), nothing of ours was written. The caller reads again.
    Changed,
}

/// Replace the existing note `rel` (under `root`) with the note text `text` in the form `form`, only if the file still holds `read`, **the bytes that
/// were read** (never the text encoded again: a note in a single-byte set that holds a byte the table does not round-trip would never match,
/// EDIT-315). The one write of an existing note's text for everything that changes a note it has read: `Vault::edit_note`, `write_rewrite`,
/// `convert_note_to_utf8` and the update of the groups of an address book. It goes through `fsutil::replace_existing_if_unchanged_in`, which
/// exchanges the two files and looks at what came out, so a program that saved between the read and the replace loses nothing (DATA-003, #1430);
/// every answer of that call is settled with the care of a checked save ([`settle_replaced`]). Our own text needs no conflict copy: it is derived
/// from what was read and is applied again to the new version. A note that was deleted meanwhile is an error of kind `NotFound`: it is not made again.
pub fn replace_note_file(tree: &TreeGuard, root: &Path, rel: &Path, read: &[u8], text: &str, form: Option<NoteForm>) -> io::Result<NoteWrite> {
    tree.covers(root)?;
    let bytes = encode_note(text, form)?;
    Ok(match replace_file_bytes(tree, root, rel, read, &bytes)? {
        BytesWrite::Written => NoteWrite::Written,
        BytesWrite::Changed { .. } => NoteWrite::Changed,
    })
}

/// The result of [`replace_file_bytes`].
#[derive(Debug, PartialEq, Eq)]
pub enum BytesWrite {
    /// The file held the bytes that were read; it holds the new bytes now.
    Written,
    /// Another program changed the file after it was read: its version is at the path, nothing of ours was written. `copy` is the conflict copy (vault
    /// relative) that a third version, which came out of the exchange, was kept as: a version the caller has not seen and must keep or handle.
    Changed { copy: Option<PathBuf> },
}

/// [`replace_note_file`] on bytes: replace the existing file `rel` (under `root`) with `bytes` only if it still holds `read`. The shared core of every
/// writer that derives new bytes from a file it read (#1432): it answers [`BytesWrite::Changed`], with the conflict copy that [`settle_replaced`]
/// made when a third version came out of the exchange. A file that was deleted meanwhile is an error of kind `NotFound`: it is not made again.
pub fn replace_file_bytes(tree: &TreeGuard, root: &Path, rel: &Path, read: &[u8], bytes: &[u8]) -> io::Result<BytesWrite> {
    tree.covers(root)?;
    let abs = abs_checked_in(root, rel)?;
    match fsutil::replace_existing_if_unchanged_in(root, &abs, read, bytes)? {
        fsutil::Replaced::Done => Ok(BytesWrite::Written),
        replaced => Ok(BytesWrite::Changed { copy: settle_replaced(root, rel, &abs, replaced, bytes)? }),
    }
}

/// [`replace_file_bytes`] for a caller that also looked at a file that **was not there** (#1433): `read` is `Some(bytes)` for a file that held them (the
/// same as [`replace_file_bytes`]: a file deleted meanwhile is an error of kind `NotFound`, not made again) and `None` for a file that was not there
/// when it was looked at: it is made only if it is still not there (`fsutil::replace_if_unchanged_in` with no expected bytes, a rename that never
/// replaces), else the answer is [`BytesWrite::Changed`], with the conflict copy that [`settle_replaced`] made of a version that came out of it. It makes no
/// folder; a path that is no vault path (`..`, a root) is an error.
pub fn write_file_bytes(tree: &TreeGuard, root: &Path, rel: &Path, read: Option<&[u8]>, bytes: &[u8]) -> io::Result<BytesWrite> {
    tree.covers(root)?;
    let Some(read) = read else {
        let abs = abs_checked_in(root, rel)?;
        return match fsutil::replace_if_unchanged_in(root, &abs, None, bytes)? {
            fsutil::Replaced::Done => Ok(BytesWrite::Written),
            replaced => Ok(BytesWrite::Changed { copy: settle_replaced(root, rel, &abs, replaced, bytes)? }),
        };
    };
    replace_file_bytes(tree, root, rel, read, bytes)
}

/// [`write_file_bytes`] for a file that needs **no lock**, so that it takes none: one that is not in the vault `vault` at all (a `known_hosts`, a calendar file
/// elsewhere), or one below the vault's folder of files of this device only ([`crate::device_local::local_dir`]), which no sync, merge or checkout touches. A file
/// anywhere else in the vault is refused and nothing is written: it has [`write_file_bytes`], with the held lock (SYNC-160).
pub fn write_unlocked_bytes(vault: Option<&Path>, root: &Path, rel: &Path, read: Option<&[u8]>, bytes: &[u8]) -> io::Result<BytesWrite> {
    let file = abs_checked_in(root, rel)?;
    if let Some(v) = vault {
        if ExportPlace::lies_in(v, &file) && !file.starts_with(crate::device_local::local_dir(v)) {
            return Err(io::Error::other("The file is in the vault, whose files are not held for this write, so nothing was written."));
        }
    }
    let replaced = match read {
        Some(read) => fsutil::replace_existing_if_unchanged_in(root, &file, read, bytes)?,
        None => fsutil::replace_if_unchanged_in(root, &file, None, bytes)?,
    };
    match replaced {
        fsutil::Replaced::Done => Ok(BytesWrite::Written),
        replaced => Ok(BytesWrite::Changed { copy: settle_replaced(root, rel, &file, replaced, bytes)? }),
    }
}

/// Where the version of another program is kept hidden after a checked replace that did not end `Done` (nothing otherwise).
fn hidden_version(replaced: &fsutil::Replaced) -> Option<PathBuf> {
    match replaced {
        fsutil::Replaced::Changed { kept } => kept.clone(),
        fsutil::Replaced::Swapped { theirs } => Some(theirs.clone()),
        fsutil::Replaced::Done => None,
    }
}

/// The error `e` of a step after which a version of another program may sit in the hidden file `hidden`: it says where that is.
fn said_hidden(hidden: &Option<PathBuf>, e: io::Error) -> io::Error {
    match hidden {
        Some(h) => io::Error::new(e.kind(), format!("{e}; the version of the other program is kept as {}", h.display())),
        None => e,
    }
}

/// Settle what a checked replace of the note `rel` (at `abs`, where `mine` was to go) that did not end `Done` left: a third version that came out
/// of the exchange, kept hidden, becomes a conflict copy; when the exchange could not be undone (`Swapped`) their version goes back to the path
/// if the path still holds exactly our bytes, else it becomes a conflict copy as well (the microseconds between that look and the rename are a window
/// left). No step may fail without the error saying where the hidden version is. Shared by the checked save ([`Vault::write_checked`]) and
/// [`replace_file_bytes`]. Returns the conflict copy that was made of a version of another program, if any (vault relative).
fn settle_replaced(root: &Path, rel: &Path, abs: &Path, replaced: fsutil::Replaced, mine: &[u8]) -> io::Result<Option<PathBuf>> {
    let hidden = hidden_version(&replaced);
    match replaced {
        // a third version came out of the exchange, kept in a hidden file: it is a conflict copy too
        fsutil::Replaced::Changed { kept: Some(third) } => keep_as_conflict(root, rel, &third).map(Some).map_err(|e| said_hidden(&hidden, e)),
        // the exchange could not be undone: our text is at the path and theirs is kept hidden
        fsutil::Replaced::Swapped { theirs } => {
            if fsutil::read(abs).is_ok_and(|now| now == mine) {
                fsutil::rename_replace(&theirs, abs).map(|()| None).map_err(|e| said_hidden(&hidden, e))
            } else {
                keep_as_conflict(root, rel, &theirs).map(Some).map_err(|e| said_hidden(&hidden, e))
            }
        }
        _ => Ok(None),
    }
}

/// Write `bytes` as `Name (conflict YYYY-MM-DD HHMM).ext` next to `rel` (under `root`), with a
/// number added when the name is taken. Never replaces a file. Returns the path (relative).
pub fn write_conflict_copy(tree: &TreeGuard, root: &Path, rel: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    tree.covers(root)?;
    // the folder and not the file: a link that took the note's place does not keep its text from being copied
    write_path(root, root.join(rel).parent().unwrap_or(root))?;
    let stamp = crate::git::stamp_now();
    let mut tried: Vec<PathBuf> = Vec::new();
    loop {
        let copy = crate::git::conflict_name(rel, &stamp, |p| fs::symlink_metadata(root.join(p)).is_ok() || tried.contains(&p.to_path_buf()));
        match fsutil::create_new(&root.join(&copy), bytes) {
            Ok(()) => return Ok(copy),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => tried.push(copy),
            Err(e) => return Err(e),
        }
    }
}

#[derive(Default)]
pub struct Vault {
    pub root: PathBuf,
    pub files: Vec<FileEntry>,
    pub folders: Vec<PathBuf>,
    /// The symbolic links of the vault, in path order: shown by the file tree, never followed (VAULT-008).
    pub links: Vec<LinkEntry>,
    /// (created, modified) of each folder, for sorting the file tree.
    pub folder_times: HashMap<PathBuf, (Option<SystemTime>, Option<SystemTime>)>,
    pub notes: HashMap<PathBuf, Arc<NoteIndex>>,
    /// Links of drawings and canvases: `text` holds one line per element text or link that has a
    /// link (see `drawing::link_lines`); `tasks` and `tags` stay empty.
    pub drawings: HashMap<PathBuf, NoteIndex>,
    /// The SVG files of the vault and the formula each holds, for the search (NAV-075).
    pub formulas: HashMap<PathBuf, FormulaIndex>,
    /// The `.base` files of the vault and their text (QUERY-044).
    pub bases: HashMap<PathBuf, BaseIndex>,
    name_index: HashMap<String, Vec<PathBuf>>,
    /// The other names of the notes that have any (LINK-020): note -> its `aliases:` as written.
    aliases: HashMap<PathBuf, Vec<String>>,
    /// Key ([`name_key`]) of an alias -> the notes that have it, in path order (LINK-020).
    alias_index: HashMap<String, Vec<PathBuf>>,
    /// The `title:` property of the notes that have one (VAULT-052).
    titles: HashMap<PathBuf, String>,
    /// The `type:` value of each note that has a usable one (`note_types::type_value`, at most `MAX_VALUE_CHARS` characters), kept per file
    /// ([`Vault::refresh_type`]): a save of one note reads that note only (LINK-067).
    type_of: HashMap<PathBuf, String>,
    /// How many notes have each value of `type_of` (a value with no note is gone).
    type_counts: HashMap<String, usize>,
    /// Moves only when a note's value came, went or changed, so the set or the counts of the values are not what they were ([`Vault::types_epoch`]).
    types_epoch: u64,
    /// Key ([`name_key`]) of a vault path (`projects/plan.md` and `projects/plan`) -> file.
    path_index: HashMap<String, PathBuf>,
    /// The notes that are a cloud client's or Shale's own conflict copy (NET-015), built with the name index.
    conflicts: HashMap<PathBuf, crate::conflict::Conflict>,
    /// Original -> its conflict copies, in path order (NET-015).
    copies: HashMap<PathBuf, Vec<PathBuf>>,
    /// Path -> position in `files`, for [`Vault::file`] (PERF-002). Built with the name index, which
    /// is rebuilt whenever the set of files changes; a rescan that only changes times keeps the order.
    file_pos: HashMap<PathBuf, usize>,
    /// Bumped whenever anything in the index changes; UI caches key off this (with `uid`, which
    /// tells one opened vault from another).
    pub generation: u64,
    /// How many of the bumps of `generation` were a key typed into plain prose (EDIT-194): they move what
    /// the index holds of the note and change no link, name or alias, so what is made from those
    /// ([`Vault::index_epoch`]) stays.
    plain_edits: u64,
    /// How many of the bumps of `generation` were a save that only gave `modified:` another value (the one kind of front matter change that is
    /// plain, VAULT-046): they change no name and no link, but the year rings that go by the modified date (LINK-056) read it ([`Vault::modified_edits`]).
    modified_edits: u64,
    /// how many edits were read again by the bytes they changed ([`Vault::set_note_text_in`], EDIT-283), for the tests
    region_edits: u64,
    /// How many times a save changed the time of a file or folder ([`Vault::refresh_times`]): the one change of what the file
    /// list shows that moves neither [`Vault::index_epoch`] nor a scan (PERF-031).
    time_changes: u64,
    /// The current run of changes that concerned one note only (PERF-012): (note, `generation` before the run, `generation` after its
    /// last change). See [`Vault::generation_without`].
    own_run: Option<(PathBuf, u64, u64)>,
    /// A number of its own for every vault that was opened in this run.
    pub uid: u64,
    /// The notes whose text or whose presence changed other than by typing, since [`Vault::take_touched`] was last asked (PPL-047).
    touched: std::collections::BTreeSet<PathBuf>,
    /// Bumped whenever a scan is merged into the index; a scan that started before is stale (NET-013).
    rescan_epoch: u64,
    /// The scan that was applied last: the epoch it left and the print of what it saw ([`Scan::print`]). The next scan finds nothing
    /// new when the index is still at that epoch and the folder has the same print (PERF-024, #1364).
    applied_print: Option<(u64, u64)>,
    /// Notes the last rename or move could not update: (path after the change, reason). Reset by
    /// every rename and move; the notes that were updated are the call's result (VAULT-016).
    pub failed_rewrites: Vec<(PathBuf, String)>,
    /// The notes a move job leaves to the window (VAULT-072), set on the job's copy of the index only.
    pub(crate) claims: Option<move_claims::Claims>,
    /// Paths of open buffers of which a failed move could not tell where the file is now (VAULT-072): nothing creates a file there.
    pub(crate) unplaced: std::collections::HashSet<PathBuf>,
    /// The files whose version on disk Shale did not write and has not kept yet (DATA-047): the next checked save keeps it first.
    pub(crate) outside: outside::OutsideVersions,
    /// The types of properties the vault declares (EDIT-183, ADR-0051): Obsidian's `.obsidian/types.json`, read with every scan
    pub prop_types: crate::properties::Declared,
    /// The library folders of this device (`@Videos/…` links, MEDIA-014): not part of the vault but
    /// of the global settings, which the app hands over each frame ([`Vault::set_libraries`]).
    libraries: Vec<Library>,
    /// The folders the settings name as filled from outside sources (NAV-076): the Unlinked notes view and the
    /// words `orphan` and `no-backlinks` leave the notes below them out ([`Vault::set_source_folders`]).
    source_folders: Vec<PathBuf>,
    /// What a search reads of the notes, kept while nothing changed (QUERY-015, [`Vault::search_snapshot`]).
    snapshot: crate::search_all::SnapCache,
    /// The notes whose reading failed with an error in Shale and that the window has not been told of yet ([`Vault::take_read_failures`], DATA-034).
    read_failures: Vec<PathBuf>,
    /// Every note the window was told of in this run: a note is told once.
    read_told: HashSet<PathBuf>,
    /// The texts that failed, for the writers that have no `Vault` ([`Vault::failed_texts`]).
    failed_texts: FailedTexts,
    /// How many times a note's text was read for the index, for the tests that count the work (PERF-008, DATA-034).
    #[cfg(test)]
    pub(crate) parses: std::sync::atomic::AtomicUsize,
    /// The diagrams of the add-ons' file formats in the link index, by path (EXT-363, #1439); see `vault/diagrams.rs`. Never part of what a rename rewrites.
    diagrams: HashMap<PathBuf, diagrams::DiagramEntry>,
    /// The suffixes the file formats of the installed add-ons claim, lower case and sorted: what makes a file a diagram candidate.
    diagram_suffixes: Vec<String>,
    /// The candidates and their times as the last scan saw them, as one number.
    diagram_print: u64,
    /// Moves when a candidate came, went or changed its time, or when the suffixes changed: the window looks at its diagrams again then.
    diagram_epoch: u64,
}

/// What the index is made from, as one number (SYNC-244).
mod print;
pub(crate) use print::print_of_disk;

/// The copy of the index for a job (VAULT-072).
mod detached;
pub mod outside;

/// What a note that cannot be read may link (ADDON-036, SYNC-141).
pub(crate) mod unread_links;

pub(crate) mod unread_folders;

/// The window's index with a count of its changes (VAULT-072).
pub mod watched;

/// The journal of a rename or move of the window and its repair at the next start (VAULT-075).
pub(crate) mod move_journal;

pub(crate) mod move_claims;

/// Whether the folder of an open vault is still there (DATA-050).
pub mod place;

/// From this many notes on, a vault is parsed on several threads.
const PARALLEL_FROM: usize = 256;

/// Why a note is shown as unreadable when Shale's own reading of its text failed (DATA-034): plain words, never the message of the panic, which can hold text of the note.
pub const READ_FAILED_WHY: &str = "Shale had an error while reading it";

/// Under test, the reading of a text that holds this fails, as an error in the parser would (no global state, so it works in every thread). It holds a bracket, so that a key typed
/// next to it is no "plain" edit that reads nothing (EDIT-194).
#[cfg(test)]
pub(crate) const PANIC_MARKER: &str = "[shale-test-reader-panic]";

/// The stamps of the texts that Shale's reading failed on in this vault (DATA-034): a text is known by its stamp whatever its path, so a writer that has no `Vault` (the layout
/// writer of an add-on, the update of group lists, both on threads of their own) can refuse to write over a note that holds one. Cloneable, shared; a stamp is never taken out
/// while the vault is open (a stamp that is left over only matches that very text).
#[derive(Clone, Default, Debug)]
pub struct FailedTexts(Arc<std::sync::Mutex<HashSet<Stamp>>>);

impl FailedTexts {
    fn add(&self, text: Stamp) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(text);
    }

    /// Did Shale's reading fail on exactly this text?
    pub fn holds(&self, text: &str) -> bool {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&Stamp::of(text))
    }

    /// The refusal of a write over the note `name` (the same words for every writer) when `text` is the text it holds, else `Ok`.
    pub fn refuse(&self, name: &str, text: &str) -> Result<(), String> {
        if self.holds(text) {
            return Err(format!("“{name}” could not be read because of an error in Shale, so it is not changed"));
        }
        Ok(())
    }
}

/// Run `read`, one reading of the text `text` of one note for the index, where a panic is caught (DATA-034, CRASH-012, #1506): `Err` says that Shale's reading failed.
/// It is the reading of one note, so the other notes of the vault are read as before and a vault opens whatever one note's text does to the parser.
pub(crate) fn guarded<T>(text: &str, read: impl FnOnce() -> T) -> Result<T, String> {
    crate::jobs::catch_job(crate::job_failure::Job::ReadNote, || {
        #[cfg(test)]
        if text.contains(PANIC_MARKER) {
            panic!("the reader of a test note fails");
        }
        #[cfg(not(test))]
        let _ = text;
        read()
    })
}

/// The index of one note's text, made apart from the vault so that notes can be parsed together.
#[derive(Default)]
struct Parsed {
    links: Vec<LinkSpan>,
    tasks: Vec<Task>,
    tags: Vec<String>,
    tag_counts: HashMap<String, usize>,
    resolved: Vec<Option<PathBuf>>,
    thread: Option<Box<crate::thread::Meta>>,
}

impl Parsed {
    fn store(self, n: &mut NoteIndex) {
        n.links = self.links;
        n.tasks = self.tasks;
        n.tags = self.tags;
        n.tag_counts = self.tag_counts;
        n.resolved = self.resolved;
        n.thread = self.thread;
    }
}

impl NoteIndex {
    /// A text that came from the disk: it is a copy of no revision of the open note (EDIT-291).
    fn set_text(&mut self, text: String) {
        self.text = text;
        self.synced = 0;
    }

    /// Did the reading of a text with this stamp fail here (an open note's buffer whose `base` it is holds the very text that failed: it is no stale copy to be replaced
    /// by this empty entry, DATA-034)?
    pub fn failed_on(&self, text: Stamp) -> bool {
        self.parse_failed == Some(text)
    }

    /// Make this entry the one of a note that Shale's reading of its text failed on: no text, no links, tasks, tags or thread, the reason in words, and what it failed on
    /// remembered by stamp (DATA-034).
    fn fail_read(&mut self) {
        // (one that failed already has lost its text: what it failed on stays remembered)
        if self.parse_failed.is_some() {
            return;
        }
        self.parse_failed = Some(Stamp::of(&self.text));
        self.unreadable = Some(READ_FAILED_WHY.to_string());
        self.synced = 0;
        self.text = String::new();
        self.links.clear();
        self.resolved.clear();
        self.tasks.clear();
        self.tags.clear();
        self.tag_counts.clear();
        self.thread = None;
    }

    /// The index after the lines `span` changed in `old` to make `new`, when nothing in them is read by the
    /// index (`Span::plain_for_index`): what lies after them moves, the rest stays (EDIT-194).
    fn shift(&mut self, span: &markdown::line_edit::Span, old: &str, new: &str) {
        for l in &mut self.links {
            l.range = span.shift_range(&l.range).expect("a link outside the changed lines");
            l.target_range = span.shift_range(&l.target_range).expect("a link outside the changed lines");
        }
        let lines = span.lines_delta(old, new);
        for t in &mut self.tasks {
            if t.check_offset >= span.old_end {
                t.line = (t.line as isize + lines) as usize;
            }
            t.check_offset = span.shift(t.check_offset).expect("a task outside the changed lines");
        }
    }
}

/// Replace the targets of links in `text`: each (old target text, new target text) pair.
fn replace_link_targets(text: &str, pairs: &[(String, String)]) -> String {
    let mut out = text.to_string();
    for l in markdown::find_links(text).into_iter().rev() {
        if let Some((_, new)) = pairs.iter().find(|(old, _)| *old == text[l.target_range.clone()]) {
            out.replace_range(l.target_range, new);
        }
    }
    out
}

/// What [`Vault::repair_moved`] did.
#[derive(Debug, Default)]
pub struct Repair {
    /// The notes whose links were rewritten.
    pub rewritten: Vec<PathBuf>,
    /// The notes that needed it and could not be rewritten.
    pub failed: Vec<RepairFailure>,
}

/// A note that [`Vault::repair_moved`] could not rewrite (ADDON-042).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairFailure {
    pub note: PathBuf,
    /// The moved paths its links named: (old, new).
    pub pairs: Vec<(PathBuf, PathBuf)>,
    pub why: String,
}

/// What a rename or move did to links elsewhere.
#[derive(Debug, Default)]
pub struct LinkUpdate {
    /// notes, drawings and canvases whose links were rewritten (their new paths)
    pub changed: Vec<PathBuf>,
    /// the formula SVGs of the renamed or moved notes that followed them, by their new paths:
    /// renamed, or only their `source=` changed (VAULT-049)
    pub formulas: Vec<PathBuf>,
    /// the formula SVGs that could not follow, with the reason (VAULT-049); the note's rename was done
    pub formula_failures: Vec<(PathBuf, String)>,
    /// the diagrams that point at the old name or place after a rename or move with "update links" on: their links are never rewritten (EXT-363, #1439), so the
    /// message names them; from the link index of the diagrams, also of an add-on that is off when its last index is known
    pub diagrams: Vec<PathBuf>,
}

/// A formula SVG that follows its note (VAULT-049): where it is once the note moved, the name it gets (the same when it keeps its
/// own), and the note's old and new path.
#[derive(Debug, Clone)]
struct FormulaStep {
    svg: PathBuf,
    to: PathBuf,
    old_note: PathBuf,
    new_note: PathBuf,
}

/// Where the path `p` is after `from` became `to` (`from` a folder when `is_dir`); `None` when it did not move.
pub(crate) fn moved_path(p: &Path, from: &Path, to: &Path, is_dir: bool) -> Option<PathBuf> {
    if p == from {
        Some(to.to_path_buf())
    } else if is_dir {
        p.strip_prefix(from).ok().map(|rest| to.join(rest))
    } else {
        None
    }
}

/// The key a link target, a file name or a vault path is compared by (NET-014): Unicode normal
/// form NFC, then lower case. A macOS file name is NFD (`e` + combining accent), a name typed or
/// completed elsewhere is NFC; both make the same key. Only a key is made from the text: the file
/// on disk and the text of a link keep their form. Every lookup of a name or a path in the index
/// goes through this.
pub fn name_key(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    s.nfc().collect::<String>().to_lowercase()
}

/// The text a new file is made with (VAULT-045, VAULT-067, VAULT-070): a note made from the text of another (a template, a copy) is a new
/// note and does not take over its `created:` and `modified:`; it gets its own when it is made, from the source where the text knows
/// them (the `date:` of a mail, the `updated:` of a ticket, the name prefix), else the time it is made. A blank text, a drawing and any
/// file that is not a Markdown note are made as they are.
pub(crate) fn new_note_text(rel: &Path, content: &str) -> io::Result<String> {
    if kind_of(rel) != FileKind::Note {
        return Ok(content.to_string());
    }
    // a new note that holds a NUL is never written, whoever makes it (#1487)
    check_note_text(content)?;
    // a new note never starts with a byte order mark: the front matter of its dates would go above it (#1479)
    let content = crate::note_props::unstamped(without_mark(content));
    Ok(crate::note_props::stamp(rel, &content, None, crate::time::now()).unwrap_or(content))
}

#[cfg(test)]
thread_local! {
    /// how many notes had their tasks read to count the open ones (tests, PERF-032)
    pub(crate) static TASK_NOTES_COUNTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The open tasks of a note (TASK-007).
fn count_open_tasks(n: &NoteIndex) -> usize {
    #[cfg(test)]
    TASK_NOTES_COUNTED.with(|c| c.set(c.get() + 1));
    n.tasks.iter().filter(|t| t.open()).count()
}

/// The key the file tree and the lists sort paths by: the path in lower case. Sort with
/// `sort_by_cached_key`, so the string is made once per element and not once per comparison.
pub fn sort_key(p: &Path) -> String {
    rel_to_string(p).to_lowercase()
}

/// Is this one name git's or Shale's own folder (`.git`, `.shale`), or what Windows reads as git's (`GIT~1`, and a name
/// with trailing dots or spaces, which Windows drops)? ASCII case-insensitive, as macOS and Windows compare names.
/// Something restored from the trash is never put there (SEC-047).
pub(crate) fn is_reserved_name(name: &str) -> bool {
    let t = name.trim_end_matches(['.', ' ']).to_ascii_lowercase();
    matches!(t.as_str(), ".git" | ".shale" | "git~1")
}

/// The first part of `rel` that [`is_reserved_name`] names.
pub(crate) fn reserved_part(rel: &Path) -> Option<String> {
    rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).find(|p| is_reserved_name(p))
}

pub fn rel_to_string(p: &Path) -> String {
    p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")
}

/// The vault's trash folder. Shale empties the date folders in it that are older than the vault setting `trash_empty_days` (VAULT-058), and nothing else in it.
pub const TRASH_DIR: &str = ".trash";
/// The folders of a vault that hold templates (TPL-001, TEX-071), vault-relative with `/`. The one definition: what is below them
/// holds placeholders and is no content of the vault's own (TASK-008).
pub const TEMPLATE_FOLDERS: [&str; 2] = ["templates/notes", "templates/tex"];

/// Whether the vault-relative `rel` is below one of the template folders ([`TEMPLATE_FOLDERS`]), compared by path components: a
/// folder merely named like the start of one (`templates/notes-old`) is not.
pub fn in_template_folder(rel: &Path) -> bool {
    TEMPLATE_FOLDERS.iter().any(|d| rel.starts_with(d))
}

/// `rel` with ` (n)` before the extension of its name (a folder: at the end); `n` 1 is `rel`. The name is worked on as bytes (`git::names`), never as text: a copy of
/// `caf\xe9.md` in the trash is `caf\xe9 (2).md`, not a name with U+FFFD that the file never had (#1535, SYNC-144). For a name that is text the result is the same as it
/// was when the name was read as text.
fn numbered(rel: &Path, n: u32, is_dir: bool) -> PathBuf {
    use crate::git::names::{os_string, raw_bytes};
    if n <= 1 {
        return rel.to_path_buf();
    }
    let Some(name) = rel.file_name().map(|s| raw_bytes(Path::new(s))) else { return rel.to_path_buf() };
    // the extension is what `Path::extension` says: after the last dot, and a dot at the start is no extension
    let dot = name.iter().rposition(|b| *b == b'.').filter(|i| *i > 0 && !is_dir);
    let mut new = name[..dot.unwrap_or(name.len())].to_vec();
    new.extend(format!(" ({n})").bytes());
    if let Some(i) = dot {
        new.extend_from_slice(&name[i..]);
    }
    rel.with_file_name(os_string(new))
}

/// Where `.trash/<YYYY-MM-DD>/<path>` came from: `<path>`. None for anything else (an old
/// entry directly in `.trash/`, a path outside the trash).
pub fn trash_origin(trash_rel: &Path) -> Option<PathBuf> {
    let mut c = trash_rel.components();
    if c.next()?.as_os_str() != TRASH_DIR {
        return None;
    }
    let day = c.next()?.as_os_str().to_str()?;
    let b = day.as_bytes();
    if b.len() != 10 || !b.iter().enumerate().all(|(i, x)| if i == 4 || i == 7 { *x == b'-' } else { x.is_ascii_digit() }) {
        return None;
    }
    let rest = c.as_path();
    (!rest.as_os_str().is_empty()).then(|| rest.to_path_buf())
}

/// `path` (inside the vault `root`) for something Shale writes: an error when it, or a folder of it
/// below the vault root, is a link (a symbolic link, on Windows also a junction), so a write never
/// leaves the vault (SEC-047, VAULT-018). Parts that do not exist yet are fine. An error too when it lies below a drive inside the vault that is away:
/// the write would go to the disk underneath (DATA-064), and when the folder of a noted vault is not the vault any more (DATA-050).
pub fn write_path(root: &Path, path: &Path) -> io::Result<PathBuf> {
    fsutil::ensure_no_links(root, path)?;
    place::check_noted(root)?;
    crate::git::drives::refuse_write(root, path)?;
    Ok(path.to_path_buf())
}

/// [`new_note_path_in`] with the limit of a typed name, for the tests of VAULT-010.
#[cfg(test)]
fn typed_path(v: &Vault, folder: &Path, name: &str) -> PathBuf {
    new_note_path_in(&v.root, folder, name, fsutil::TYPED_NAME_MAX)
}

/// The naming of a new note (VAULT-010, VAULT-018, VAULT-027) for the vault at `root`: a name with `/` is a path, `..` and empty parts are dropped, a `folder` outside the vault is the root, and a taken name is numbered.
pub(crate) fn new_note_path_in(root: &Path, folder: &Path, name: &str, max_bytes: usize) -> PathBuf {
    let folder = VaultPath::new(folder).unwrap_or_default();
    first_free(folder.as_path(), name, None, max_bytes, |p| fs::symlink_metadata(root.join(p)).is_ok())
}

/// [`new_note_path_in`] for a file of another kind, whose name ends in `suffix` (`.drawio`, lower case) and keeps it.
pub(crate) fn new_file_path_in(root: &Path, folder: &Path, name: &str, suffix: &str, max_bytes: usize) -> PathBuf {
    let folder = VaultPath::new(folder).unwrap_or_default();
    first_free(folder.as_path(), name, Some(suffix), max_bytes, |p| fs::symlink_metadata(root.join(p)).is_ok())
}

/// The path [`new_note_path_in`] gives `name` in `folder` when no file has it: the name without a number.
pub(crate) fn unnumbered_note_path(folder: &Path, name: &str) -> PathBuf {
    first_free(folder, name, None, fsutil::TYPED_NAME_MAX, |_| false)
}

/// The name of a note as a title: its file name without `.md`.
pub(crate) fn title_of_path(rel: &Path) -> String {
    markdown::strip_md_ext(&rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).to_string()
}

fn first_free(folder: &Path, name: &str, suffix: Option<&str>, max_bytes: usize, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let name = name.trim().trim_start_matches('/');
    // the file name is cut below, when the extension and a number are known
    let count = name.split('/').count();
    let mut parts: Vec<String> = name.split('/').enumerate().map(|(i, p)| markdown::sanitize_note_name_max(p, if i + 1 == count { usize::MAX } else { fsutil::TYPED_NAME_MAX })).filter(|s| !s.is_empty()).collect();
    if parts.is_empty() {
        parts.push("Untitled".into());
    }
    let file = parts.pop().unwrap();
    let mut dir = if name.contains('/') { PathBuf::new() } else { folder.to_path_buf() };
    for p in parts {
        dir.push(p);
    }
    let (stem, ext) = if let Some(suffix) = suffix {
        (crate::drawing::excalidraw_md::strip_suffix_ci(&file, suffix).unwrap_or(&file).to_string(), suffix.trim_start_matches('.'))
    } else if let Some(s) = crate::drawing::excalidraw_md::strip_suffix_ci(&file, ".excalidraw.md") {
        (s.to_string(), "excalidraw.md")
    } else if let Some(s) = crate::drawing::excalidraw_md::strip_suffix_ci(&file, ".excalidraw") {
        (s.to_string(), "excalidraw")
    } else {
        (markdown::strip_md_ext(&file).to_string(), "md")
    };
    // the stem is cut so that the number and the extension still fit
    let fit = |suffix: &str| {
        let budget = max_bytes.saturating_sub(ext.len() + 1 + suffix.len());
        let stem = fsutil::portable_name(&stem, budget);
        let stem = if stem.is_empty() { "Untitled".to_string() } else { stem };
        dir.join(format!("{stem}{suffix}.{ext}"))
    };
    let mut candidate = fit("");
    let mut i = 1;
    while taken(&candidate) {
        candidate = fit(&format!(" {i}"));
        i += 1;
    }
    candidate
}

/// [`Vault::abs_checked`] as a function of the vault's folder `root`, for a thread that holds no `Vault` (the writer of the add-ons' notes, EXT-118).
pub(crate) fn abs_checked_in(root: &Path, rel: &Path) -> io::Result<PathBuf> {
    let checked = VaultPath::new(rel).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("“{}”: {e}", rel.display())))?;
    if checked.as_path().as_os_str().is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "that is the vault itself"));
    }
    let abs = root.join(rel);
    // a folder that is a link leads out of the vault: nothing is written through it (SEC-047)
    fsutil::ensure_no_links(root, abs.parent().unwrap_or(root))?;
    place::check_noted(root)?;
    // `abs` itself, not its folder: it may be the drive, and then it is not made again (DATA-064)
    crate::git::drives::refuse_write(root, &abs)?;
    Ok(abs)
}

/// The `n`-th name of an export `file`: the name itself for 1, `name (2).ext`, `name (3).ext` … next to it after (DATA-016). The caller writes each with
/// [`write_export_new`] and takes the next number when the name is taken, so an export never replaces a file it was not asked to.
pub fn numbered_export_path(file: &Path, n: u32) -> PathBuf {
    if n <= 1 {
        return file.to_path_buf();
    }
    let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = file.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    file.with_file_name(format!("{stem} ({n}){ext}"))
}

/// Where an export is written, said once (SYNC-149): inside the vault, which needs the lock on its files (the guard is in the value), or outside it, which
/// is the person's own place and needs none. Made by [`ExportPlace::of`], the one function that compares the target with the vault's folder; the writers
/// ([`write_export`], [`write_export_new`]) refuse `Outside` for a path that is in the vault, so a caller cannot leave the lock out by calling it wrong.
#[derive(Clone, Copy)]
pub enum ExportPlace<'a> {
    InVault(&'a TreeGuard, &'a Path),
    Outside(&'a Path),
}

impl<'a> ExportPlace<'a> {
    /// Whether `file` lies in the vault at `root`: by its path as it is written, or once the links of its existing part are followed (a file behind a
    /// link in the vault leads out of it, and the vault's rules for links then apply: SEC-047). Both are compared as stored (`known_vaults::canonical`), with
    /// no look at a part that is not there yet. No vault (`root` empty): never.
    pub fn lies_in(root: &Path, file: &Path) -> bool {
        if root.as_os_str().is_empty() {
            return false;
        }
        if file.starts_with(root) {
            return true;
        }
        let root = crate::known_vaults::canonical(root);
        let mut existing = file;
        let mut rest: Vec<&std::ffi::OsStr> = Vec::new();
        loop {
            if existing.exists() {
                let mut full = crate::known_vaults::canonical(existing);
                full.extend(rest.iter().rev());
                return full.starts_with(&root);
            }
            match (existing.file_name(), existing.parent()) {
                (Some(name), Some(parent)) => {
                    rest.push(name);
                    existing = parent;
                }
                _ => return false,
            }
        }
    }

    /// The place of `file`: in the vault with its lock (`tree`) when it lies there, outside otherwise. A file in the vault and no guard is an error that
    /// says so, and nothing is written.
    pub fn of(root: &Path, file: &'a Path, tree: Option<&'a TreeGuard>) -> io::Result<ExportPlace<'a>> {
        match (Self::lies_in(root, file), tree) {
            (false, _) => Ok(ExportPlace::Outside(file)),
            (true, Some(tree)) => {
                // before a folder is made for the file: not where the vault is gone or another folder stands (DATA-050)
                tree.covers(root)?;
                crate::git::drives::refuse_write(root, file)?;
                Ok(ExportPlace::InVault(tree, file))
            }
            (true, None) => Err(io::Error::other("The file is in the vault, whose files are not held for this write, so nothing was written.")),
        }
    }

    /// The file.
    pub fn file(&self) -> &'a Path {
        match self {
            ExportPlace::InVault(_, file) | ExportPlace::Outside(file) => file,
        }
    }

    /// Whether the file is inside the vault at `root`: checked again by the writers (the guard is of this vault, or the file is not in it).
    fn inside(&self, root: &Path) -> io::Result<bool> {
        match self {
            ExportPlace::InVault(tree, file) => {
                tree.covers(root)?;
                if Self::lies_in(root, file) {
                    Ok(true)
                } else {
                    Err(io::Error::other("The file is not in the vault, so nothing was written."))
                }
            }
            ExportPlace::Outside(file) if Self::lies_in(root, file) => Err(io::Error::other("The file is in the vault, whose files are not held for this write, so nothing was written.")),
            ExportPlace::Outside(_) => Ok(false),
        }
    }
}

/// Write the bytes of an export to `place`, with its folders, all or nothing. `place` is where the person
/// said (the default is `<vault>/exports/<name>`): inside the vault at `root` no link in its path is
/// followed (an error, nothing is made or written behind it, SEC-047) and the lock on its files is held; outside the vault it is the person's
/// own place, and a link at the file itself, which they may keep there, is followed.
pub fn write_export(root: &Path, place: ExportPlace, bytes: &[u8]) -> io::Result<()> {
    let inside = place.inside(root)?;
    let file = place.file();
    if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
        if inside {
            write_path(root, dir)?;
        }
        let made = if inside { fsutil::make_dirs_in(root, dir) } else { fs::create_dir_all(dir) };
        made.map_err(|e| io::Error::new(e.kind(), format!("Could not create the folder: {e}")))?;
    }
    if inside {
        fsutil::write_atomic_in(root, file, bytes)
    } else {
        fsutil::write_atomic_follow(file, bytes)
    }
}

/// [`write_export`] that never replaces: the file is created (`AlreadyExists` when something, also a link, is there already, and nothing is written), with the same
/// rules for links and folders (DATA-016, #1387). The check and the write are one step.
pub fn write_export_new(root: &Path, place: ExportPlace, bytes: &[u8]) -> io::Result<()> {
    let inside = place.inside(root)?;
    let file = place.file();
    if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
        if inside {
            write_path(root, dir)?;
        }
        // (a file where the folder should be is `AlreadyExists` of the folder: that is no taken name, so it must not read as one)
        let made = if inside { fsutil::make_dirs_in(root, dir) } else { fs::create_dir_all(dir) };
        made.map_err(|e| {
            let kind = if e.kind() == io::ErrorKind::AlreadyExists { io::ErrorKind::Other } else { e.kind() };
            io::Error::new(kind, format!("Could not create the folder: {e}"))
        })?;
    }
    if inside {
        fsutil::ensure_no_links(root, file)?;
    }
    fsutil::create_new(file, bytes)
}

/// [`Vault::trash`] for a vault folder that is not held as a `Vault` (a background job of the TeX
/// template sets, TEX-006): the move into `.trash/<date>/`, without any index to bring up to date.
pub fn move_to_trash(tree: &TreeGuard, root: &Path, rel: &Path) -> io::Result<PathBuf> {
    tree.covers(root)?;
    let checked = VaultPath::new(rel).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("“{}”: {e}", rel.display())))?;
    if checked.as_path().as_os_str().is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "that is the vault itself"));
    }
    let day = Path::new(TRASH_DIR).join(crate::today::today_string());
    write_path(root, &root.join(&day))?;
    write_path(root, root.join(rel).parent().unwrap_or(root))?;
    crate::git::drives::refuse_move(root, &root.join(rel))?;
    let is_dir = fs::symlink_metadata(root.join(rel)).map(|m| m.is_dir()).unwrap_or(false);
    for n in 1..=1000 {
        let dest = day.join(numbered(rel, n, is_dir));
        if let Some(parent) = root.join(&dest).parent() {
            fsutil::make_dirs_in(root, parent)?;
        }
        match fsutil::rename_noreplace(&root.join(rel), &root.join(&dest)) {
            Ok(()) => {
                // a folder is kept whole in the trash with a note of where it came from (VAULT-059)
                if is_dir {
                    crate::trash::note_folder(tree, root, &day, &numbered(rel, n, true), rel);
                }
                return Ok(dest);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("there are too many files with that name in today's trash"))
}

/// A copy of the file `rel` as it is now in `.trash/<date>/<path>` (a number is added when the name is taken), the file itself stays: what is kept before a
/// re-import replaces it (#1376, ADR-0003). An error means no copy was made, and the caller replaces nothing.
pub fn copy_to_trash(tree: &TreeGuard, root: &Path, rel: &Path) -> io::Result<PathBuf> {
    tree.covers(root)?;
    VaultPath::new(rel).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("“{}”: {e}", rel.display())))?;
    let day = Path::new(TRASH_DIR).join(crate::today::today_string());
    write_path(root, &root.join(&day))?;
    write_path(root, root.join(rel).parent().unwrap_or(root))?;
    crate::git::drives::refuse_move(root, &root.join(rel))?;
    for n in 1..=1000 {
        let dest = day.join(numbered(rel, n, false));
        if let Some(parent) = root.join(&dest).parent() {
            fsutil::make_dirs_in(root, parent)?;
        }
        match fsutil::copy_new(&root.join(rel), &root.join(&dest)) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
            Ok(()) => return Ok(dest),
        }
    }
    Err(io::Error::other("there are too many files with that name in today's trash"))
}

#[cfg(test)]
thread_local! {
    /// How many notes [`Vault::refresh_type`] read the `type:` of on this thread, for the tests that count the work of a save (LINK-067).
    pub(crate) static TYPE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
thread_local! {
    /// How many times [`Vault::rescan`] ran on this thread, for the tests that bound it (ADDON-038).
    pub(crate) static RESCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// For one note, during a rename or move: its path after the change, its text, and each link
/// that resolved with the file it must point to after the change. No link at all: the note could not be read (VAULT-081).
type RewritePlan = (PathBuf, String, Vec<(LinkSpan, PathBuf)>);

/// The links of a vault noted before a batch of moves ([`Vault::link_snapshot`], ADDON-038).
pub struct LinkSnapshot(Vec<RewritePlan>);

impl LinkSnapshot {
    /// For each note or drawing of the snapshot: its path before the moves, and every path its links pointed at (ADDON-042).
    pub fn targets(&self) -> Vec<(PathBuf, Vec<PathBuf>)> {
        self.0.iter().map(|(src, _, links)| (src.clone(), links.iter().map(|(_, want)| want.clone()).collect())).collect()
    }
}

/// Does a link target start with `./` or `../` (relative to the linking note)?
fn is_relative_link(target: &str) -> bool {
    target.starts_with("./") || target.starts_with("../")
}

/// `base` joined with the `/`-separated `target`, with `.` and `..` worked out, as a
/// `/`-separated string. `None` if it climbs above the vault root.
pub fn normalize_path(base: &Path, target: &str) -> Option<String> {
    let mut parts: Vec<String> = base.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    for p in target.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p.to_string()),
        }
    }
    Some(parts.join("/"))
}

/// The way from the folder `from_dir` to `to`, written with `../` (or `./` when it goes down).
fn relative_link(from_dir: &Path, to: &Path) -> String {
    let a: Vec<_> = from_dir.components().collect();
    let b: Vec<_> = to.components().collect();
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut out: Vec<String> = vec!["..".into(); a.len() - same];
    out.extend(b[same..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned()));
    let s = out.join("/");
    if s.starts_with("../") {
        s
    } else {
        format!("./{s}")
    }
}

/// `edits` (range in `text` -> new text) applied to `text`; ranges that don't fit are skipped.
fn apply_edits(text: &str, mut edits: Vec<(std::ops::Range<usize>, String)>) -> String {
    edits.sort_by_key(|e| std::cmp::Reverse(e.0.start));
    let mut out = text.to_string();
    for (r, t) in edits {
        if r.end <= out.len() && out.is_char_boundary(r.start) && out.is_char_boundary(r.end) {
            out.replace_range(r, &t);
        }
    }
    out
}

pub fn kind_of(path: &Path) -> FileKind {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if crate::drawing::excalidraw_md::is_drawing_path(path) {
        FileKind::Drawing
    } else if name.ends_with(".md") {
        FileKind::Note
    } else if crate::bases::is_base_path(path) {
        FileKind::Base
    } else if crate::text_view::kind::is_text_name(&name) {
        FileKind::Text
    } else {
        FileKind::Other
    }
}

fn link_name_of(path: &Path, kind: FileKind) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match kind {
        FileKind::Note => markdown::strip_md_ext(&name).to_string(),
        // Obsidian links to `Plan.excalidraw.md` as `[[Plan.excalidraw]]`
        FileKind::Drawing => crate::drawing::excalidraw_md::strip_suffix_ci(&name, ".md").unwrap_or(&name).to_string(),
        _ => name,
    }
}

/// The stamp a note was indexed with; None when it must be read again at the next scan (a note
/// that could not be decoded is tried again every time, the cause may be gone; one that Shale's reading failed on is not).
fn known_stamp(n: &NoteIndex) -> Option<FileStamp> {
    // a file that Shale's reading failed on is not read again until it changes: the same file would fail the same way at every scan (DATA-034)
    n.mtime.filter(|_| n.unreadable.is_none() || n.parse_failed.is_some())
}

/// What a scan starts from: the vault folder and the stamps the index holds (see [`Vault::scan_input`]).
pub struct ScanInput {
    root: PathBuf,
    uid: u64,
    epoch: u64,
    /// The print of the last applied scan; none when the index changed in structure since
    applied_print: Option<u64>,
    notes: KnownStamps,
    drawings: KnownStamps,
    formulas: KnownStamps,
    bases: KnownStamps,
}

/// The stamps the index holds, for the scan's worker: all paths in one buffer (no allocation per
/// path, no spare capacity) and a sorted list of spans into it, looked up by binary search (#521).
#[derive(Default)]
struct KnownStamps {
    paths: Vec<u8>,
    /// (start, end, stamp), sorted by the path bytes
    entries: Vec<(usize, usize, Option<FileStamp>)>,
}

impl KnownStamps {
    fn new<'a>(items: impl ExactSizeIterator<Item = (&'a Path, Option<FileStamp>)> + Clone) -> Self {
        let mut paths = Vec::with_capacity(items.clone().map(|(p, _)| p.as_os_str().len()).sum());
        let mut entries = Vec::with_capacity(items.len());
        for (p, stamp) in items {
            let start = paths.len();
            paths.extend_from_slice(p.as_os_str().as_encoded_bytes());
            entries.push((start, paths.len(), stamp));
        }
        entries.sort_unstable_by(|a, b| paths[a.0..a.1].cmp(&paths[b.0..b.1]));
        Self { paths, entries }
    }

    /// The stamp held for `rel`; None when unknown or without a stamp.
    fn get(&self, rel: &Path) -> Option<FileStamp> {
        let key = rel.as_os_str().as_encoded_bytes();
        let i = self.entries.binary_search_by(|(s, e, _)| self.paths[*s..*e].cmp(key)).ok()?;
        self.entries[i].2
    }
}

/// A note the scan had to read, with the stamp the index held when the scan began.
struct ReadNote {
    known: Option<FileStamp>,
    stamp: Option<FileStamp>,
    text: Result<(String, Option<NoteForm>), String>,
}

/// A drawing the scan had to read, with the stamp the index held when the scan began.
struct ReadDrawing {
    known: Option<FileStamp>,
    stamp: Option<FileStamp>,
    links: String,
    /// Shale's reading of the drawing failed: it has no links (DATA-034)
    failed: bool,
    /// why the file could not be read (another program holds it, no permission): the next scan tries again (VAULT-081)
    unread: Option<String>,
}

/// An SVG file the scan had to read, with the stamp the index held when the scan began.
struct ReadFormula {
    known: Option<FileStamp>,
    stamp: Option<FileStamp>,
    svg: Option<Arc<crate::math::svg::FormulaSvg>>,
}

/// A `.base` file the scan had to read, with the stamp the index held when the scan began.
struct ReadBase {
    known: Option<FileStamp>,
    stamp: Option<FileStamp>,
    text: Result<String, String>,
}

/// The result of walking the vault folder: all the file system work of a rescan, nothing of the
/// index. Made by [`ScanInput::run`], put into the index by [`Vault::apply_scan`].
pub struct Scan {
    uid: u64,
    epoch: u64,
    files: Vec<FileEntry>,
    folders: Vec<PathBuf>,
    links: Vec<LinkEntry>,
    folder_times: HashMap<PathBuf, (Option<SystemTime>, Option<SystemTime>)>,
    notes: HashMap<PathBuf, ReadNote>,
    drawings: HashMap<PathBuf, ReadDrawing>,
    formulas: HashMap<PathBuf, ReadFormula>,
    bases: HashMap<PathBuf, ReadBase>,
    /// The types of properties the vault declares (EDIT-183), read from `.obsidian/types.json`
    prop_types: crate::properties::Declared,
    /// What the folder looks like, as one number: see [`Scan::print_of`]
    print: u64,
    /// Whether the scan brings anything the index does not have: see [`Scan::is_news`]
    news: bool,
    /// How long the walk, the stats and the reads took
    pub took: Duration,
}

impl Scan {
    /// Whether there is anything to put into the index: a file that was read because its stamp changed, or a folder that looks
    /// different from the last scan that was applied (a file or folder that came, went or has another time, a link, a declared
    /// type), or an index that changed in structure since that scan. When not, [`Vault::apply_scan`] would change nothing.
    pub fn is_news(&self) -> bool {
        self.news
    }

    /// Everything of the folder that the index takes as it is, as one number. A note that cannot be read is in it with its
    /// reason: it has no stamp, so every scan reads it again (DATA-008), and that alone is nothing new.
    fn print_of(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let h = &mut DefaultHasher::new();
        for f in &self.files {
            (&f.rel, f.kind, f.created, f.modified).hash(h);
        }
        for f in &self.folders {
            (f, self.folder_times.get(f)).hash(h);
        }
        self.links.hash(h);
        self.prop_types.in_order().hash(h);
        let mut unreadable: Vec<(&PathBuf, &String)> = self.notes.iter().filter_map(|(rel, n)| Some((rel, n.text.as_ref().err()?))).collect();
        unreadable.extend(self.drawings.iter().filter_map(|(rel, d)| Some((rel, d.unread.as_ref()?))));
        unreadable.sort();
        unreadable.hash(h);
        h.finish()
    }

    /// The scan with its print, compared with what was applied last.
    fn compared_with(mut self, applied: Option<u64>) -> Scan {
        self.print = self.print_of();
        let read = self.drawings.values().any(|d| d.known.is_some() || d.unread.is_none()) || !self.formulas.is_empty() || !self.bases.is_empty() || self.notes.values().any(|n| n.known.is_some() || n.text.is_ok());
        self.news = read || applied != Some(self.print);
        self
    }
}

impl ScanInput {
    /// The vault folder this scan walks.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Walk the folder, stat every file and read the notes and drawings whose stamp changed. Slow
    /// on a network share: not for the UI thread.
    pub fn run(self) -> Scan {
        let began = Instant::now();
        let mut files = Vec::new();
        let mut folders = Vec::new();
        let mut links = Vec::new();
        walk(&self.root, Path::new(""), &mut files, &mut folders, &mut links);
        links.sort_by_cached_key(|l: &LinkEntry| sort_key(&l.rel));
        let folder_times = folders
            .iter()
            .map(|f: &PathBuf| {
                let m = fs::metadata(self.root.join(f)).ok();
                let modified = m.as_ref().and_then(|m| m.modified().ok());
                (f.clone(), (m.as_ref().and_then(|m| m.created().ok()).or(modified), modified))
            })
            .collect();
        files.sort_by_cached_key(|f: &FileEntry| sort_key(&f.rel));
        folders.sort_by_cached_key(|f| sort_key(f));
        let mut notes = HashMap::new();
        let mut drawings = HashMap::new();
        let mut formulas = HashMap::new();
        let mut bases = HashMap::new();
        for f in &files {
            match f.kind {
                FileKind::Other if crate::math::svg::is_svg_target(&f.link_name) => {
                    let known = self.formulas.get(&f.rel);
                    let abs = self.root.join(&f.rel);
                    let stamp = FileStamp::of(&abs);
                    if known.is_some() && known == stamp {
                        continue;
                    }
                    formulas.insert(f.rel.clone(), ReadFormula { known, stamp, svg: crate::math::svg::read_file(&abs).map(Arc::new) });
                }
                FileKind::Drawing => {
                    let known = self.drawings.get(&f.rel);
                    if let Some(read) = read_drawing(&self.root, &f.rel, known) {
                        drawings.insert(f.rel.clone(), read);
                    }
                }
                FileKind::Base => {
                    let known = self.bases.get(&f.rel);
                    let abs = self.root.join(&f.rel);
                    let stamp = FileStamp::of(&abs);
                    if known.is_some() && known == stamp {
                        continue;
                    }
                    let text = if fs::metadata(&abs).is_ok_and(|m| m.len() > crate::bases::read::MAX_BYTES as u64) {
                        Err(format!("The base is larger than {} KiB", crate::bases::read::MAX_BYTES / 1024))
                    } else {
                        fsutil::read_to_string(&abs).map_err(|e| e.to_string())
                    };
                    bases.insert(f.rel.clone(), ReadBase { known, stamp, text });
                }
                FileKind::Note => {
                    let known = self.notes.get(&f.rel);
                    let abs = self.root.join(&f.rel);
                    let stamp = FileStamp::of(&abs);
                    if known.is_some() && known == stamp {
                        continue;
                    }
                    let text = scan_note_file(&abs);
                    notes.insert(f.rel.clone(), ReadNote { known, stamp, text });
                }
                _ => {}
            }
        }
        let prop_types = read_prop_types(&self.root);
        let scan = Scan { uid: self.uid, epoch: self.epoch, files, folders, links, folder_times, notes, drawings, formulas, bases, prop_types, print: 0, news: true, took: began.elapsed() };
        scan.compared_with(self.applied_print)
    }
}

/// Read a drawing's links if its stamp is not `known`; None when it is unchanged.
fn read_drawing(root: &Path, rel: &Path, known: Option<FileStamp>) -> Option<ReadDrawing> {
    let abs = root.join(rel);
    let stamp = FileStamp::of(&abs);
    if known.is_some() && known == stamp {
        return None;
    }
    // an unreadable drawing simply has no links, and neither has one whose reading fails with an error in Shale (DATA-034)
    let text = fsutil::read_to_string(&abs);
    // (a file that is no text stays one until it changes)
    let unread = text.as_ref().err().filter(|e| e.kind() != io::ErrorKind::InvalidData).map(|e| e.to_string());
    let text = text.ok();
    let read = guarded(text.as_deref().unwrap_or_default(), || text.as_deref().and_then(|t| crate::drawing::Scene::from_file_text(rel, t).ok().map(|s| crate::drawing::link_lines(&s, rel, t))).unwrap_or_default());
    let failed = read.is_err();
    Some(ReadDrawing { known, stamp: stamp.filter(|_| unread.is_none()), links: read.unwrap_or_default(), failed, unread })
}

/// The types of properties a vault declares: Obsidian's `.obsidian/types.json` (EDIT-183). A file that is missing,
/// too big or no such file declares nothing.
fn read_prop_types(root: &Path) -> crate::properties::Declared {
    let path = root.join(".obsidian").join("types.json");
    match fs::metadata(&path) {
        Ok(m) if m.is_file() && m.len() <= crate::properties::MAX_TYPES_BYTES as u64 => crate::fsutil::read_to_string(&path).map(|t| crate::properties::Declared::from_obsidian(&t)).unwrap_or_default(),
        _ => Default::default(),
    }
}

/// How long to wait before the next rescan after one that took `last`: the 3 s of DATA-002, or
/// ten times the scan if that is longer, so a slow share is not scanned all the time (NET-013).
pub fn rescan_interval(last: Duration) -> Duration {
    RESCAN_EVERY.max(last.saturating_mul(10))
}

/// The time between rescans (DATA-002).
pub const RESCAN_EVERY: Duration = Duration::from_secs(3);

#[cfg(test)]
thread_local! {
    /// What a test does between the scan of [`Vault::open_existing`] and its second look at the folder.
    pub(crate) static AFTER_SCAN: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
    /// What a test does between the write of a checked save and its second look at the folder, once.
    pub(crate) static AFTER_WRITE: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
}

fn missing(root: &Path) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, crate::i18n::tr_args("vault-missing", &[("folder", &root.display().to_string())]))
}

impl Vault {
    /// A vault for a test: a folder that is missing is made. The program has no call that makes one while it opens (DATA-050).
    #[cfg(test)]
    pub(crate) fn open(root: &Path) -> io::Result<Vault> {
        if !root.is_dir() {
            fs::create_dir_all(root)?;
        }
        Vault::open_existing(root)
    }

    /// Open a vault that must be there: a folder that is missing is an error and nothing is made (VAULT-001, DATA-050). Every
    /// caller of the program opens with this one, except the window's own load ([`Vault::open_chosen`]).
    pub fn open_existing(root: &Path) -> io::Result<Vault> {
        let v = Vault::read_folder(root)?;
        // (a folder that went while it was read reads as empty, and an open vault may have been replaced: an export or a publish
        // must not take that for the vault)
        place::check(root)?;
        Ok(v)
    }

    /// The open of the folder the person chose in the window: whatever is at that path is taken, also when the vault that was open
    /// there was another folder. The window notes it ([`place::set`]) when it has taken it in.
    pub(crate) fn open_chosen(root: &Path) -> io::Result<Vault> {
        let v = Vault::read_folder(root)?;
        if !root.is_dir() {
            return Err(missing(root));
        }
        Ok(v)
    }

    fn read_folder(root: &Path) -> io::Result<Vault> {
        if !root.is_dir() {
            return Err(missing(root));
        }
        static NEXT_UID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let mut v = Vault { root: root.to_path_buf(), uid: NEXT_UID.fetch_add(1, std::sync::atomic::Ordering::Relaxed), ..Default::default() };
        let scan = v.walk();
        v.merge(scan);
        #[cfg(test)]
        if let Some(run) = AFTER_SCAN.with(std::cell::Cell::take) {
            run(root);
        }
        Ok(v)
    }

    /// Which state of which vault the file list shows: (`uid`, scans merged, `generation`). The
    /// files, folders and their times only change when a scan is merged (PERF-011).
    pub(crate) fn tree_state(&self) -> (u64, u64, u64) {
        (self.uid, self.rescan_epoch, self.generation)
    }

    /// Which state of which vault the rows of the file list are made from (PERF-031). The rows are the files, folders, links and
    /// conflict copies, which change only when a scan is merged (`rescan_epoch`: a rename, a move, a new or a trashed file ends in
    /// one), in the order of the sort. A sort by name reads nothing else, so a key typed or a note saved moves nothing. A sort by
    /// time reads the times of the files and folders and the `created:` and `modified:` of the notes: a save that changed a
    /// time counts (`time_changes`), and so does every change of the index but a key typed into plain prose, which cannot
    /// reach the front matter (`index_epoch`).
    pub(crate) fn file_list_state(&self, by_time: bool) -> (u64, u64, u64, u64) {
        (self.uid, self.rescan_epoch, if by_time { self.index_epoch() } else { 0 }, if by_time { self.time_changes } else { 0 })
    }

    pub fn abs(&self, rel: &Path) -> PathBuf {
        self.root.join(rel)
    }

    /// The path of `rel` on disk, for something that changes files: an error unless `rel` stays
    /// inside the vault (no `..`, not absolute), as a last guard behind VAULT-018.
    pub(crate) fn abs_checked(&self, rel: &Path) -> io::Result<PathBuf> {
        abs_checked_in(&self.root, rel)
    }

    /// Walk the folder again, here and now. Files whose stamp did not change are not re-read.
    /// Returns the notes whose content changed on disk. The window uses [`Vault::scan_input`]
    /// and [`Vault::apply_scan`] instead, so the file system is not touched on the UI thread (NET-013).
    pub fn rescan(&mut self) -> Vec<PathBuf> {
        let scan = self.walk();
        // a folder that is gone reads as an empty vault: the index keeps what it has (DATA-050)
        if place::check(&self.root).is_err() {
            return Vec::new();
        }
        self.merge(scan)
    }

    fn walk(&self) -> Scan {
        #[cfg(test)]
        RESCANS.with(|c| c.set(c.get() + 1));
        self.scan_input().run()
    }

    /// What a scan needs to know of the index, copied so the scan can run on another thread.
    pub fn scan_input(&self) -> ScanInput {
        ScanInput {
            root: self.root.clone(),
            uid: self.uid,
            epoch: self.rescan_epoch,
            applied_print: self.applied_print.filter(|(epoch, _)| *epoch == self.rescan_epoch).map(|(_, print)| print),
            notes: KnownStamps::new(self.notes.iter().map(|(r, n)| (r.as_path(), known_stamp(n)))),
            drawings: KnownStamps::new(self.drawings.iter().map(|(r, d)| (r.as_path(), d.mtime))),
            formulas: KnownStamps::new(self.formulas.iter().map(|(r, f)| (r.as_path(), f.mtime))),
            bases: KnownStamps::new(self.bases.iter().map(|(r, b)| (r.as_path(), b.mtime))),
        }
    }

    /// Put the result of a scan into the index. `None` (nothing changed) when the result is stale:
    /// it belongs to another vault, or the vault was scanned or changed in structure (created,
    /// renamed, moved, trashed) after the scan started. A note or drawing that was saved or
    /// re-read after the scan started keeps what the index has (NET-013).
    pub fn apply_scan(&mut self, scan: Scan) -> Option<Vec<PathBuf>> {
        if scan.uid != self.uid || scan.epoch != self.rescan_epoch {
            return None;
        }
        let print = scan.print;
        let changed = self.merge(scan);
        self.applied_print = Some((self.rescan_epoch, print));
        Some(changed)
    }

    fn merge(&mut self, mut scan: Scan) -> Vec<PathBuf> {
        // before the notes are touched: a snapshot still holding them would make every edit a copy
        self.snapshot.clear();
        self.rescan_epoch += 1;
        let files = std::mem::take(&mut scan.files);
        let folders = std::mem::take(&mut scan.folders);
        self.links = std::mem::take(&mut scan.links);
        self.folder_times = std::mem::take(&mut scan.folder_times);
        self.prop_types = std::mem::take(&mut scan.prop_types);
        let mut changed = Vec::new();
        let mut seen = HashSet::new();
        let (mut drawings_changed, mut seen_drawings) = (Vec::new(), HashSet::new());
        // the same paths in the same places: the position index of `file` stays right
        let mut structure_changed = files.len() != self.files.len() || folders != self.folders || files.iter().zip(&self.files).any(|(a, b)| a.rel != b.rel);
        for f in &files {
            if f.kind == FileKind::Drawing {
                seen_drawings.insert(f.rel.clone());
                if let Some(read) = scan.drawings.remove(&f.rel) {
                    if self.apply_drawing_read(&f.rel, read) {
                        drawings_changed.push(f.rel.clone());
                    }
                }
                continue;
            }
            if f.kind != FileKind::Note {
                continue;
            }
            seen.insert(f.rel.clone());
            let Some(read) = scan.notes.remove(&f.rel) else { continue };
            // saved or read again since the scan began: what the index holds is newer
            if self.notes.get(&f.rel).map(|n| &**n).and_then(known_stamp) != read.known {
                continue;
            }
            // never an empty text for a file that could not be read (DATA-008)
            let (text, form, unreadable) = match read.text {
                Ok((t, form)) => (t, form, None),
                Err(e) => (String::new(), None, Some(e)),
            };
            let differs = self.notes.get(&f.rel).map(|n| n.text != text || n.unreadable != unreadable || n.form != form).unwrap_or(true);
            let entry = Arc::make_mut(self.notes.entry(f.rel.clone()).or_default());
            entry.mtime = read.stamp;
            if differs {
                entry.set_text(text);
                (entry.unreadable, entry.form, entry.parse_failed) = (unreadable, form, None);
                changed.push(f.rel.clone());
                self.refresh_type(&f.rel);
            }
        }
        let mut formulas_changed = false;
        let mut seen_formulas = HashSet::new();
        for f in files.iter().filter(|f| f.kind == FileKind::Other && crate::math::svg::is_svg_target(&f.link_name)) {
            seen_formulas.insert(f.rel.clone());
            let Some(read) = scan.formulas.remove(&f.rel) else { continue };
            // read again since the scan began: what the index holds is newer
            if self.formulas.get(&f.rel).and_then(|e| e.mtime) != read.known {
                continue;
            }
            let entry = self.formulas.entry(f.rel.clone()).or_default();
            entry.mtime = read.stamp;
            if entry.svg != read.svg {
                entry.svg = read.svg;
                formulas_changed = true;
            }
        }
        let formulas_before = self.formulas.len();
        self.formulas.retain(|k, _| seen_formulas.contains(k));
        formulas_changed |= formulas_before != self.formulas.len();
        let mut bases_changed = false;
        let mut seen_bases = HashSet::new();
        for f in files.iter().filter(|f| f.kind == FileKind::Base) {
            seen_bases.insert(f.rel.clone());
            let Some(read) = scan.bases.remove(&f.rel) else { continue };
            // read again since the scan began: what the index holds is newer
            if self.bases.get(&f.rel).and_then(|e| e.mtime) != read.known {
                continue;
            }
            let (text, unreadable): (Arc<str>, _) = match read.text {
                Ok(t) => (t.into(), None),
                Err(e) => (Arc::from(""), Some(e)),
            };
            let entry = self.bases.entry(f.rel.clone()).or_default();
            entry.mtime = read.stamp;
            if entry.text != text || entry.unreadable != unreadable {
                entry.text = text;
                entry.unreadable = unreadable;
                bases_changed = true;
            }
        }
        let bases_before = self.bases.len();
        self.bases.retain(|k, _| seen_bases.contains(k));
        bases_changed |= bases_before != self.bases.len();
        let before = self.notes.len() + self.drawings.len();
        self.retain_notes(&seen);
        self.drawings.retain(|k, _| seen_drawings.contains(k));
        structure_changed |= before != self.notes.len() + self.drawings.len();
        structure_changed |= self.track_diagrams(&files);
        self.files = files;
        self.folders = folders;
        if structure_changed || !changed.is_empty() || !drawings_changed.is_empty() {
            self.rebuild_name_index();
            let aliases_changed = self.rebuild_aliases();
            if structure_changed || aliases_changed {
                self.reparse_all();
            } else {
                for c in &changed {
                    self.reparse(c);
                }
                for c in &drawings_changed {
                    self.reparse_drawing(c);
                }
            }
            self.generation += 1;
        } else if formulas_changed || bases_changed {
            self.generation += 1;
        }
        self.touch(changed)
    }

    /// Keep the notes of `changed` for [`Vault::take_touched`].
    fn touch(&mut self, changed: Vec<PathBuf>) -> Vec<PathBuf> {
        self.touched.extend(changed.iter().cloned());
        changed
    }

    /// Forget the notes the scan did not see, and their `type:` (LINK-067).
    fn retain_notes(&mut self, seen: &HashSet<PathBuf>) {
        let mut gone = Vec::new();
        self.notes.retain(|k, _| {
            let keep = seen.contains(k);
            if !keep {
                gone.push(k.clone());
            }
            keep
        });
        for rel in gone {
            self.set_type(&rel, None);
            self.touched.insert(rel);
        }
    }

    /// The notes that a scan found new, changed or gone and the notes that were written since the last call (PPL-047).
    pub fn take_touched(&mut self) -> std::collections::BTreeSet<PathBuf> {
        std::mem::take(&mut self.touched)
    }

    /// Put what the scan read of the drawing `rel` into the index, unless it was read again since the scan began (what the index holds is newer); whether its links changed.
    fn apply_drawing_read(&mut self, rel: &Path, read: ReadDrawing) -> bool {
        if self.current_drawing_stamp(rel) != read.known {
            return false;
        }
        if read.failed {
            self.note_read_failure(rel);
        }
        let entry = self.drawings.entry(rel.to_path_buf()).or_default();
        entry.mtime = read.stamp;
        entry.unreadable = read.unread;
        let differs = entry.text != read.links;
        entry.text = read.links;
        differs
    }

    fn current_drawing_stamp(&self, rel: &Path) -> Option<FileStamp> {
        self.drawings.get(rel).and_then(|d| d.mtime)
    }

    /// Read the aliases of every note again (LINK-020); whether any note's aliases are not what they
    /// were, so the links that resolved by an alias or by a name must be resolved again.
    fn rebuild_aliases(&mut self) -> bool {
        let mut now: HashMap<PathBuf, Vec<String>> = HashMap::new();
        let mut titles: HashMap<PathBuf, String> = HashMap::new();
        let mut failed = Vec::new();
        for (rel, n) in &self.notes {
            // (a note whose reading fails has no names: it is made an unreadable note below)
            let Ok((title, a)) = guarded(&n.text, || (markdown::title_property(&n.text), markdown::aliases(&n.text))) else {
                failed.push(rel.clone());
                continue;
            };
            if let Some(t) = title.filter(|_| !self.is_shadow_copy(rel)) {
                titles.insert(rel.clone(), t);
            }
            if !a.is_empty() && !self.is_shadow_copy(rel) {
                now.insert(rel.clone(), a);
            }
        }
        for rel in &failed {
            self.mark_read_failed(rel);
        }
        self.titles = titles;
        let changed = now != self.aliases;
        self.aliases = now;
        self.index_aliases();
        changed
    }

    /// Make the alias index from `aliases`: an alias that is the note's own name is no second name.
    fn index_aliases(&mut self) {
        self.alias_index.clear();
        for (rel, names) in &self.aliases {
            let own = self.file(rel).map(|f| name_key(&f.link_name));
            for a in names {
                let key = name_key(a);
                if own.as_deref() != Some(key.as_str()) {
                    self.alias_index.entry(key).or_default().push(rel.clone());
                }
            }
        }
        self.alias_index.values_mut().for_each(|v| v.sort_by_cached_key(|p| sort_key(p)));
    }

    /// The aliases of the note `rel`, as it wrote them (LINK-020).
    pub fn aliases_of(&self, rel: &Path) -> &[String] {
        self.aliases.get(rel).map_or(&[], Vec::as_slice)
    }

    /// The `title:` property of the note `rel` (VAULT-052).
    pub fn title_property_of(&self, rel: &Path) -> Option<&str> {
        self.titles.get(rel).map(String::as_str)
    }

    /// The title the note `rel` shows (VAULT-052): its `title:` property, else the title line of its
    /// name (VAULT-025). `None` for a path that is no file of the vault.
    pub fn shown_title(&self, rel: &Path) -> Option<String> {
        self.title_property_of(rel).map(str::to_string).or_else(|| self.file(rel).map(FileEntry::title))
    }

    /// The titles of the notes a person can look for (VAULT-052): the title line where the name has a
    /// date prefix, and the `title:` property, each once per note (case ignored), in path order. For the
    /// link completion and the quick switcher.
    pub fn all_titles(&self) -> Vec<(String, &Path)> {
        let mut out: Vec<(String, &Path)> = Vec::new();
        for f in self.files.iter().filter(|f| f.kind == FileKind::Note && !self.is_shadow_copy(&f.rel)) {
            let line = f.title();
            let mut own = vec![name_key(&f.link_name)];
            if name_key(&line) != own[0] && !line.contains(['|', '[', ']']) {
                own.push(name_key(&line));
                out.push((line, f.rel.as_path()));
            }
            if let Some(t) = self.title_property_of(&f.rel).filter(|t| !own.contains(&name_key(t)) && !t.contains(['|', '[', ']'])) {
                out.push((t.to_string(), f.rel.as_path()));
            }
        }
        out.sort_by_cached_key(|(t, p)| (name_key(t), sort_key(p)));
        out
    }

    /// Every alias of the vault with its note, in path order (LINK-020): for the link completion.
    pub fn all_aliases(&self) -> Vec<(&str, &Path)> {
        let mut out: Vec<(&str, &Path)> = self.aliases.iter().flat_map(|(rel, names)| names.iter().map(move |a| (a.as_str(), rel.as_path()))).collect();
        out.sort_by_cached_key(|(a, p)| (name_key(a), sort_key(p)));
        out
    }

    /// The notes a name finds (LINK-002, LINK-020): the files of that name, or, when there is
    /// none, the notes that have it as an alias. The flag says which of the two.
    fn named(&self, key: &str) -> Option<(&Vec<PathBuf>, bool)> {
        match self.name_index.get(key) {
            Some(c) => Some((c, false)),
            None => self.alias_index.get(key).map(|c| (c, true)),
        }
    }

    /// Whether the link name `target` finds its note only as an alias of it (LINK-020), not as a
    /// file name or a path: the exports then print the name as it was written (LINK-024).
    pub fn is_alias_link(&self, target: &str) -> bool {
        let t = target.trim();
        !t.is_empty() && !t.contains('/') && matches!(self.named(&name_key(t)), Some((_, true)))
    }

    fn rebuild_name_index(&mut self) {
        self.snapshot.clear();
        self.name_index.clear();
        self.path_index.clear();
        self.file_pos = self.files.iter().enumerate().map(|(i, f)| (f.rel.clone(), i)).collect();
        self.conflicts = self.find_conflicts();
        self.copies.clear();
        for (copy, c) in &self.conflicts {
            if let Some(o) = &c.original {
                self.copies.entry(o.clone()).or_default().push(copy.clone());
            }
        }
        self.copies.values_mut().for_each(|v| v.sort_by_cached_key(|p| sort_key(p)));
        for f in &self.files {
            // a copy next to its original is no second note of that name (NET-015)
            if self.is_shadow_copy(&f.rel) {
                continue;
            }
            self.name_index.entry(name_key(&f.link_name)).or_default().push(f.rel.clone());
            // also allow the full file name (`Note.md`, `Plan.excalidraw.md`)
            let full = f.rel.file_name().map(|n| name_key(&n.to_string_lossy())).unwrap_or_default();
            if full != name_key(&f.link_name) {
                self.name_index.entry(full).or_default().push(f.rel.clone());
            }
            let path = name_key(&rel_to_string(&f.rel));
            if let Some(short) = crate::drawing::excalidraw_md::strip_suffix_ci(&path, ".md") {
                // an exact file name wins over `X.md` written without its `.md`
                self.path_index.entry(short.to_string()).or_insert_with(|| f.rel.clone());
            }
            // two files whose paths differ only in case or normal form: the first one stays (NET-014)
            let taken_by_a_full_path = self.path_index.get(&path).is_some_and(|other| name_key(&rel_to_string(other)) == path);
            if !taken_by_a_full_path {
                self.path_index.insert(path, f.rel.clone());
            }
        }
    }

    /// The conflict copies among the notes, each with its original when that file exists in the same folder.
    fn find_conflicts(&self) -> HashMap<PathBuf, crate::conflict::Conflict> {
        let mut out = HashMap::new();
        for f in self.files.iter().filter(|f| f.kind.is_note_or_drawing()) {
            let Some((client, name)) = f.rel.file_name().and_then(|n| crate::conflict::original_of(&n.to_string_lossy())) else { continue };
            let original = f.rel.with_file_name(name);
            let original = self.file_pos.contains_key(&original).then_some(original);
            out.insert(f.rel.clone(), crate::conflict::Conflict { client, original });
        }
        out
    }

    /// The conflict copy `rel` is (NET-015): a note, with the client that made it and its original.
    pub fn conflict_of(&self, rel: &Path) -> Option<&crate::conflict::Conflict> {
        self.conflicts.get(rel)
    }

    /// The conflict copies of the note `rel` that exist (NET-015).
    pub fn copies_of(&self, rel: &Path) -> &[PathBuf] {
        self.copies.get(rel).map_or(&[], |v| v.as_slice())
    }

    /// Put `text` into today's trash as a file next to where `rel` was, named `Name (label).md` (a
    /// number after it when taken): the way to keep a text that is about to be replaced (NET-015).
    pub fn trash_text(&self, tree: &TreeGuard, rel: &Path, label: &str, text: &str) -> io::Result<PathBuf> {
        self.trash_bytes(tree, rel, label, text.as_bytes())
    }

    /// [`Vault::trash_text`] for bytes that are not UTF-8 (the original of a note converted to UTF-8, DATA-008).
    pub fn trash_bytes(&self, tree: &TreeGuard, rel: &Path, label: &str, bytes: &[u8]) -> io::Result<PathBuf> {
        tree.covers(&self.root)?;
        let day = Path::new(TRASH_DIR).join(crate::today::today_string());
        let want = day.join(rel);
        write_path(&self.root, &self.abs(&day))?;
        write_path(&self.root, self.abs(&want).parent().unwrap_or(&self.root))?;
        crate::git::drives::refuse_move(&self.root, &self.abs(rel))?;
        let mut tried: Vec<PathBuf> = Vec::new();
        loop {
            // (the copy keeps the bytes of the name, #1535; the conflict copies of SYNC-140 keep `numbered_name`)
            let dest = crate::git::numbered_name_exact(&want, label, |p| fs::symlink_metadata(self.abs(p)).is_ok() || tried.contains(&p.to_path_buf()));
            if let Some(parent) = self.abs(&dest).parent() {
                fsutil::make_dirs_in(&self.root, parent)?;
            }
            match fsutil::create_new(&self.abs(&dest), bytes) {
                Ok(()) => return Ok(dest),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => tried.push(dest),
                Err(e) => return Err(e),
            }
        }
    }

    /// A conflict copy whose original exists: left out of links, graph, search, tasks and tags (NET-015).
    pub fn is_shadow_copy(&self, rel: &Path) -> bool {
        self.conflicts.get(rel).is_some_and(|c| c.original.is_some())
    }

    /// The embeds `![[…]]` of the files that `wanted` accepts, by the file each resolves to, read from the link index of the
    /// notes (no file is read; conflict copies with an original are left out, NET-015). In the order of the notes of the
    /// vault, then of the text of each (EDIT-152, NAV-075).
    pub fn embeds_where(&self, wanted: impl Fn(&Path) -> bool) -> HashMap<PathBuf, Vec<Embed>> {
        let mut out: HashMap<PathBuf, Vec<Embed>> = HashMap::new();
        for f in &self.files {
            let Some(note) = self.notes.get(&f.rel).filter(|_| !self.is_shadow_copy(&f.rel)) else { continue };
            for (link, target) in note.links.iter().zip(&note.resolved) {
                let Some(target) = target.as_ref().filter(|t| link.embed && wanted(t)) else { continue };
                let start = note.text[..link.range.start].rfind('\n').map_or(0, |n| n + 1);
                let line = note.text[..start].matches('\n').count();
                let end = note.text[start..].find('\n').map_or(note.text.len(), |n| start + n);
                out.entry(target.clone()).or_default().push(Embed {
                    rel: f.rel.clone(),
                    line,
                    col: link.range.start - start,
                    range: link.range.clone(),
                    text: note.text[start..end].trim().to_string(),
                    front: crate::markdown::front_matter_lines(&note.text),
                });
            }
        }
        out
    }

    /// Every embed of `file` in the notes, in the order of the notes and of their text (EDIT-152).
    pub fn embeds_of(&self, file: &Path) -> Vec<Embed> {
        self.embeds_where(|t| t == file).remove(file).unwrap_or_default()
    }

    fn reparse_all(&mut self) {
        self.snapshot.clear();
        // the notes are independent: many of them are parsed on several threads (PERF-008)
        let mut keys: Vec<&PathBuf> = self.notes.keys().collect();
        let threads = if keys.len() >= PARALLEL_FROM { std::thread::available_parallelism().map_or(1, |n| n.get()).min(8) } else { 1 };
        let chunk = keys.len().div_ceil(threads).max(1);
        let this = &*self;
        let parsed: Vec<(PathBuf, Option<Parsed>)> = if threads == 1 {
            keys.iter().map(|k| ((*k).clone(), this.parse_note(k))).collect()
        } else {
            std::thread::scope(|scope| {
                let handles: Vec<_> = keys.chunks_mut(chunk).map(|part| scope.spawn(move || part.iter().map(|k| ((*k).clone(), this.parse_note(k))).collect::<Vec<_>>())).collect();
                handles.into_iter().flat_map(|h| h.join().expect("a parsing thread")).collect()
            })
        };
        // a note whose reading failed is an unreadable one now (DATA-034); when it had names, what the others resolved by them is made again (it has none any more, so it
        // cannot fail again and this is the one repeat)
        let mut named = false;
        for (rel, p) in parsed {
            match p {
                Some(p) => {
                    if let Some(n) = self.notes.get_mut(&rel) {
                        p.store(Arc::make_mut(n));
                    }
                }
                None => {
                    self.mark_read_failed(&rel);
                    named |= self.forget_names(&rel);
                }
            }
        }
        if named {
            return self.reparse_all();
        }
        let keys: Vec<PathBuf> = self.drawings.keys().cloned().collect();
        for k in keys {
            self.reparse_drawing(&k);
        }
        self.reparse_diagrams();
    }

    /// Read a drawing's links again if the file changed. Returns true if its links changed.
    fn index_drawing(&mut self, rel: &Path) -> bool {
        let known = self.current_drawing_stamp(rel);
        let Some(read) = read_drawing(&self.root, rel, known) else { return false };
        self.apply_drawing_read(rel, read)
    }

    fn reparse_drawing(&mut self, rel: &Path) {
        let Some(d) = self.drawings.get(rel) else { return };
        // a drawing whose link text fails to read has no links (DATA-034)
        let links = match guarded(&d.text, || markdown::find_links(&d.text)) {
            Ok(links) => links,
            Err(_) => {
                self.note_read_failure(rel);
                Vec::new()
            }
        };
        let resolved = links.iter().map(|l| self.resolve(&l.target, Some(rel))).collect();
        let d = self.drawings.get_mut(rel).unwrap();
        d.links = links;
        d.resolved = resolved;
    }

    /// Notes and drawings with their link index.
    fn linkers(&self) -> impl Iterator<Item = (&PathBuf, &NoteIndex)> {
        self.notes.iter().map(|(p, n)| (p, &**n)).chain(self.drawings.iter())
    }

    /// [`Vault::linkers`] without the conflict copies that have an original (NET-015).
    fn visible_linkers(&self) -> impl Iterator<Item = (&PathBuf, &NoteIndex)> {
        self.linkers().filter(|(p, _)| !self.is_shadow_copy(p))
    }

    fn reparse(&mut self, rel: &Path) {
        self.snapshot.clear();
        match self.parse_note(rel) {
            Some(parsed) => {
                if let Some(n) = self.notes.get_mut(rel) {
                    parsed.store(Arc::make_mut(n));
                }
            }
            None => {
                self.mark_read_failed(rel);
                // what the note named is not named any more: the links of the others that resolved by it are made again
                if self.forget_names(rel) {
                    self.reparse_all();
                }
            }
        }
    }

    /// A note's reading failed with an error in Shale: its entry is the one of a note that cannot be read ([`NoteIndex::fail_read`]), it has no `type:`, and the window is
    /// told once (DATA-034). The file is not touched.
    fn mark_read_failed(&mut self, rel: &Path) {
        self.snapshot.clear();
        let Some(n) = self.notes.get_mut(rel) else { return };
        let n = Arc::make_mut(n);
        n.fail_read();
        if let Some(text) = n.parse_failed {
            self.failed_texts.add(text);
        }
        self.set_type(rel, None);
        self.note_read_failure(rel);
    }

    /// Queue `rel` for [`Vault::take_read_failures`], once for each note of the run.
    fn note_read_failure(&mut self, rel: &Path) {
        if self.read_told.insert(rel.to_path_buf()) {
            self.read_failures.push(rel.to_path_buf());
        }
    }

    /// The notes whose reading failed with an error in Shale since the last call, each once for a run (the window tells the person, DATA-034).
    pub fn take_read_failures(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.read_failures)
    }

    /// Take the `title:` and the aliases of the note `rel` out of the name indexes; whether it had aliases (the links that resolved by one must be resolved again).
    fn forget_names(&mut self, rel: &Path) -> bool {
        self.titles.remove(rel);
        let had = self.aliases.remove(rel).is_some();
        if had {
            self.index_aliases();
        }
        had
    }

    /// What each of `links` of the note `rel` resolves to, as the index holds it.
    fn resolve_links(&self, rel: &Path, links: &[LinkSpan]) -> Vec<Option<PathBuf>> {
        links.iter().map(|l| self.resolve(&l.target, Some(rel))).collect()
    }

    /// What the links of `text` resolve to, were it the text of the note `rel`, as the index would hold it (a link inside a comment is none): for a sink that reads a
    /// note's text without its comments and the person's versions and wants the files that text shows (EXT-159).
    pub fn targets_of_text(&self, rel: &Path, text: &str) -> Vec<PathBuf> {
        self.resolve_links(rel, &markdown::find_links(text)).into_iter().flatten().collect()
    }

    /// What the index holds of the text of the note `rel`: its links (and what they resolve to),
    /// tasks and tags. `None` when Shale's reading of the text failed (DATA-034): the caller makes the note an unreadable one.
    fn parse_note(&self, rel: &Path) -> Option<Parsed> {
        #[cfg(test)]
        self.parses.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(n) = self.notes.get(rel) else { return Some(Parsed::default()) };
        let (links, tasks, tags, tag_counts, thread) = guarded(&n.text, || {
            let links = markdown::find_links(&n.text);
            let tasks = markdown::find_tasks(&n.text);
            let mut tag_counts = HashMap::new();
            for t in markdown::find_tags(&n.text).into_iter().map(|t| t.1).chain(markdown::frontmatter_tags(&n.text)) {
                *tag_counts.entry(t).or_insert(0) += 1;
            }
            let mut tags: Vec<String> = tag_counts.keys().cloned().collect();
            tags.sort();
            (links, tasks, tags, tag_counts, crate::thread::Meta::parse(&n.text).map(Box::new))
        })
        .ok()?;
        let resolved = self.resolve_links(rel, &links);
        Some(Parsed { links, tasks, tags, tag_counts, resolved, thread })
    }

    /// What the index holds of the note that a new parse of `text` would not make (tests of the incremental index, EDIT-283).
    #[cfg(test)]
    pub(crate) fn index_fault(&self, rel: &Path, text: &str) -> Option<String> {
        let n = self.notes.get(rel)?;
        if n.text != text {
            return Some(format!("the index holds another text: {:?} for {text:?}", n.text));
        }
        let fresh = self.parse_note(rel)?;
        let same = (&n.links, &n.tasks, &n.tags, &n.tag_counts, &n.resolved) == (&fresh.links, &fresh.tasks, &fresh.tags, &fresh.tag_counts, &fresh.resolved);
        (!same).then(|| format!("links {:?}, tasks {:?}, tags {:?}; a new parse: links {:?}, tasks {:?}, tags {:?}; text {text:?}", n.links, n.tasks, n.tags, fresh.links, fresh.tasks, fresh.tags))
    }

    /// Update the index from an editor buffer (the file itself is written separately).
    pub fn set_note_text(&mut self, rel: &Path, text: &str) {
        self.set_note_text_in(rel, text, None, None);
    }

    /// [`Vault::set_note_text`] for a buffer whose editor knows the bytes it changed (`region`, from its block table): the index of the bytes
    /// before and after them is kept, and only those bytes are read again, so a key costs the blocks it is in, not the note (EDIT-283). A region
    /// that is not the change from the text the index holds is not used.
    ///
    /// `revs` are the revisions of the buffer's text before and after the change ([`crate::doc_text::DocText`]): when the index's copy is that of
    /// the revision before (`synced`), it is the text the region goes on from and is not compared with it again (EDIT-291).
    pub fn set_note_text_in(&mut self, rel: &Path, text: &str, region: Option<crate::note_blocks::EditRegion>, revs: Option<(u64, u64)>) {
        let after = revs.map_or(0, |r| r.1);
        if let Some(r) = &region {
            let trusted = revs.is_some_and(|(before, _)| before != 0 && self.notes.get(rel).is_some_and(|n| n.synced == before));
            if let Some(plain) = self.splice_region(rel, text, r, trusted) {
                if let Some(n) = self.notes.get_mut(rel) {
                    Arc::make_mut(n).synced = after;
                }
                self.snapshot.clear();
                self.plain_edits += u64::from(plain);
                self.region_edits += 1;
                self.bump_for(rel);
                return;
            }
        }
        // (an entry that Shale's reading failed on holds no text: the same text is no news for it either, it is read again below)
        if self.notes.get(rel).is_some_and(|n| n.text == text && n.parse_failed.is_none()) {
            if let Some(n) = self.notes.get_mut(rel).filter(|n| n.synced != after) {
                Arc::make_mut(n).synced = after;
            }
            return;
        }
        self.snapshot.clear();
        let known = self.notes.contains_key(rel);
        let entry = Arc::make_mut(self.notes.entry(rel.to_path_buf()).or_default());
        entry.synced = after;
        let old = std::mem::replace(&mut entry.text, text.to_string());
        // a note that Shale's reading failed on is read again from this text, in full: it is no unreadable note any more unless it fails again (DATA-034)
        let was_failed = entry.parse_failed.take().is_some();
        if was_failed {
            entry.unreadable = None;
        }
        // a key typed into plain prose moves the places in the index and changes nothing else (EDIT-194)
        // (a save that stamps only `modified:` changes the front matter and nothing the index holds: VAULT-046, LINK-031)
        let plain = markdown::line_edit::Span::between(&old, text).filter(|s| !was_failed && (s.plain_for_index(&old, text) || s.plain_for_modified(&old, text)));
        // a key typed into plain prose reaches no front matter, so the note's `type:` is read again only for any other change (LINK-067)
        if plain.is_none() {
            self.refresh_type(rel);
        }
        if self.read_failed(rel) {
            // the reading failed already (the `type:`): the note is an unreadable one, and what it named is not named any more (DATA-034)
            if self.forget_names(rel) {
                self.reparse_all();
                self.generation += 1;
                return;
            }
        } else if let Some(span) = plain {
            self.modified_edits += u64::from(span.plain_for_modified(&old, text));
            if let Some(entry) = self.notes.get_mut(rel) {
                Arc::make_mut(entry).shift(&span, &old, text);
            }
            self.plain_edits += 1;
        } else if self.refresh_aliases(rel, text) {
            self.reparse_all();
            self.generation += 1;
            return;
        } else {
            self.reparse(rel);
        }
        // only this note changed, unless it was not in the index yet
        if known {
            self.bump_for(rel);
        } else {
            self.generation += 1;
        }
    }

    /// The index of the note `rel` after the bytes `r.old` of its text became `r.new` of `text`: the links, tasks and tags of what lies before and
    /// after them are kept (moved), those of the bytes are made again from them alone. `None`, and nothing changed, when the front matter may
    /// have changed or the region is not the difference between the index's text and `text`; else whether the change left the links, tasks and
    /// tags the same but for where they lie (what is made from the index stays then, as for a plain key, EDIT-194).
    fn splice_region(&mut self, rel: &Path, text: &str, r: &crate::note_blocks::EditRegion, trusted: bool) -> Option<bool> {
        let entry = self.notes.get(rel)?;
        // an entry that Shale's reading failed on holds no text to go on from (DATA-034)
        if entry.parse_failed.is_some() {
            return None;
        }
        let (old, new) = (entry.text.as_bytes(), text.as_bytes());
        let fits = r.old.start == r.new.start && r.old.end <= old.len() && r.new.end <= new.len() && old.len() - r.old.len() == new.len() - r.new.len();
        // (a copy that is the text of the revision the edit goes on from is the same before and after the region, which is not read again; a
        // build with assertions still compares)
        let same_around = || old[..r.old.start] == new[..r.new.start] && old[r.old.end..] == new[r.new.end..];
        debug_assert!(!trusted || !fits || same_around(), "the vault's copy of a text it says it has is that text");
        if !fits || !(trusted || same_around()) || !text.is_char_boundary(r.new.end) || !entry.text.is_char_boundary(r.old.end) {
            return None;
        }
        // the first block holds the front matter, whose aliases and title the whole path reads; an index that is not what this reads is made again
        if r.old.start == 0 || entry.tag_counts.len() != entry.tags.len() {
            return None;
        }
        let (before, after) = (&entry.text[r.old.clone()], &text[r.new.clone()]);
        // the reading comes first, before anything is changed: when it fails there is nothing to undo and the whole path decides (DATA-034)
        let read = guarded(after, || {
            let off = markdown::comments::Off::set(r.comments_off);
            let links = markdown::find_links(after);
            let read = (links, markdown::find_tasks(after), markdown::find_tags(after), markdown::find_tags(before));
            drop(off);
            read
        });
        let (links, tasks, new_tags, old_tags) = read.ok()?;
        let resolved: Vec<Option<PathBuf>> = links.iter().map(|l| self.resolve(&l.target, Some(rel))).collect();
        let lines = after.matches('\n').count() as isize - before.matches('\n').count() as isize;
        let delta = r.new.len() as isize - r.old.len() as isize;
        let moved = |at: usize| (at as isize + delta) as usize;
        let entry = Arc::make_mut(self.notes.get_mut(rel)?);
        // links and what they resolve to: those before the bytes stay, those inside them are made again, those after them move, in the
        // list itself (the links are in the order of the text, so each part is a run, EDIT-292)
        let first = entry.links.partition_point(|l| l.range.end <= r.old.start);
        let past = first + entry.links[first..].partition_point(|l| l.range.start < r.old.end);
        let made_links = links.len();
        let new_links = links.into_iter().map(|mut l| {
            l.range = l.range.start + r.new.start..l.range.end + r.new.start;
            l.target_range = l.target_range.start + r.new.start..l.target_range.end + r.new.start;
            l
        });
        let dropped: Vec<LinkSpan> = entry.links.splice(first..past, new_links).collect();
        drop(entry.resolved.splice(first..past, resolved));
        let same_links = dropped.len() == made_links
            && dropped.iter().zip(&entry.links[first..first + made_links]).all(|(a, b)| (&a.target, &a.heading, &a.alias, a.embed, a.markdown_style) == (&b.target, &b.heading, &b.alias, b.embed, b.markdown_style));
        for l in &mut entry.links[first + made_links..] {
            l.range = moved(l.range.start)..moved(l.range.end);
            l.target_range = moved(l.target_range.start)..moved(l.target_range.end);
        }
        // tasks
        let (mut kept, mut tail, mut dropped) = (Vec::new(), Vec::new(), Vec::new());
        for mut t in std::mem::take(&mut entry.tasks) {
            if t.check_offset < r.old.start {
                kept.push(t);
            } else if t.check_offset >= r.old.end {
                t.check_offset = moved(t.check_offset);
                t.line = (t.line as isize + lines) as usize;
                tail.push(t);
            } else {
                dropped.push(t);
            }
        }
        let task_key = |t: &Task| (t.done, t.kind, t.text.clone(), t.indent, t.due.clone());
        let same_tasks = dropped.len() == tasks.len() && dropped.iter().zip(&tasks).all(|(a, b)| task_key(a) == task_key(b));
        kept.extend(tasks.into_iter().map(|mut t| {
            t.check_offset += r.new.start;
            t.line += r.line;
            t
        }));
        kept.extend(tail);
        entry.tasks = kept;
        // tags
        let same_tags = old_tags.iter().map(|t| &t.1).eq(new_tags.iter().map(|t| &t.1));
        for (_, t) in &old_tags {
            if let Some(n) = entry.tag_counts.get_mut(t) {
                *n -= 1;
                if *n == 0 {
                    entry.tag_counts.remove(t);
                }
            }
        }
        for (_, t) in new_tags {
            *entry.tag_counts.entry(t).or_insert(0) += 1;
        }
        entry.tags = entry.tag_counts.keys().cloned().collect();
        entry.tags.sort();
        entry.text.replace_range(r.old.clone(), after);
        Some(same_links && same_tasks && same_tags)
    }

    /// The texts that Shale's reading failed on, shared with the writers that run without this `Vault` (DATA-034).
    pub fn failed_texts(&self) -> FailedTexts {
        self.failed_texts.clone()
    }

    /// Did Shale's reading of the note `rel` fail with an error in Shale (DATA-034)?
    pub fn read_failed(&self, rel: &Path) -> bool {
        self.notes.get(rel).is_some_and(|n| n.parse_failed.is_some())
    }

    /// The notes whose reading failed with an error in Shale, in path order (DATA-034): they have no text in the index, so what is made from the index (a plan of a push, a
    /// site) would have left them out as if they were gone; the callers say so, or do not go on.
    pub fn read_failed_notes(&self) -> Vec<&Path> {
        let mut out: Vec<&Path> = self.notes.iter().filter(|(_, n)| n.parse_failed.is_some()).map(|(rel, _)| rel.as_path()).collect();
        out.sort();
        out
    }

    /// Move `generation` for a change that concerned the note `rel` only and joins (or starts) its run (PERF-012).
    fn bump_for(&mut self, rel: &Path) {
        let before = self.generation_without(rel);
        self.generation += 1;
        self.own_run = Some((rel.to_path_buf(), before, self.generation));
    }

    /// `generation` as it was before the changes that concerned the note `rel` only (its text, its times) since the last change of
    /// anything else: what the backlinks and unlinked mentions of `rel` are keyed by, as neither depends on `rel`'s own text (PERF-012).
    /// Every other bump of `generation` ends the run, so it is `generation` itself then.
    pub fn generation_without(&self, rel: &Path) -> u64 {
        match &self.own_run {
            Some((r, before, last)) if r == rel && *last == self.generation => *before,
            _ => self.generation,
        }
    }

    /// The note whose own changes (its text, its times) are all that changed `generation` since the last change of anything else, and
    /// `generation` as it was before them: what a list that does not read that note's text is kept by, whichever note it is (PERF-050).
    pub fn current_own_run(&self) -> Option<(&Path, u64)> {
        match &self.own_run {
            Some((r, before, last)) if *last == self.generation => Some((r.as_path(), *before)),
            _ => None,
        }
    }

    /// `generation` without the keys typed into plain prose: what depends on the names and links of the
    /// vault (the editor's links, which exist or not) is made again only when this changes (EDIT-194).
    pub fn index_epoch(&self) -> u64 {
        self.generation - self.plain_edits
    }

    /// How many saves only gave a `modified:` another value (LINK-056): the one change of a note's dates that moves no [`Vault::index_epoch`].
    /// The graph that shows the modified dates is made again when it moves, after the typing has settled.
    pub fn modified_edits(&self) -> u64 {
        self.modified_edits
    }

    /// The aliases of the note `rel` after its text became `text`; whether they changed (LINK-020).
    fn refresh_aliases(&mut self, rel: &Path, text: &str) -> bool {
        let Ok((title, now)) = guarded(text, || (markdown::title_property(text), markdown::aliases(text))) else {
            // the reading failed: the note is an unreadable one and has no names (DATA-034)
            self.mark_read_failed(rel);
            return self.forget_names(rel);
        };
        match title.filter(|_| !self.is_shadow_copy(rel)) {
            Some(t) => self.titles.insert(rel.to_path_buf(), t),
            None => self.titles.remove(rel),
        };
        if self.aliases_of(rel) == now.as_slice() || self.is_shadow_copy(rel) {
            return false;
        }
        if now.is_empty() {
            self.aliases.remove(rel);
        } else {
            self.aliases.insert(rel.to_path_buf(), now);
        }
        self.index_aliases();
        true
    }

    /// The notes as a search reads them (QUERY-015), made once and handed out again until the
    /// files or a note change: a search of an unchanged vault copies nothing.
    pub fn search_snapshot(&self) -> Arc<crate::search_all::Snapshot> {
        self.snapshot.get(self)
    }

    pub fn file(&self, rel: &Path) -> Option<&FileEntry> {
        self.file_pos.get(rel).and_then(|&i| self.files.get(i))
    }

    /// Find the file a link target points to. `from` is the note containing the link.
    ///
    /// A target without `/` is a name (LINK-002). A target with `/` is a path (LINK-010): from the
    /// vault root, or from the linking note when it starts with `./` or `../`; the linking note's
    /// folder is tried as a base only when the root path does not exist. A path never falls back
    /// to the name.
    pub fn resolve(&self, target: &str, from: Option<&Path>) -> Option<PathBuf> {
        let target = target.trim();
        if target.is_empty() {
            return from.map(|p| p.to_path_buf());
        }
        let from_dir = from.and_then(|f| f.parent()).unwrap_or(Path::new(""));
        if target.contains('/') {
            let find = |p: Option<String>| p.and_then(|p| self.path_index.get(&name_key(&p)).cloned());
            if is_relative_link(target) {
                return find(normalize_path(from_dir, target));
            }
            let t = target.trim_start_matches('/');
            return find(normalize_path(Path::new(""), t)).or_else(|| if from.is_some() && !target.starts_with('/') { find(normalize_path(from_dir, t)) } else { None });
        }
        let (cands, _) = self.named(&name_key(target))?;
        if cands.len() == 1 {
            return Some(cands[0].clone());
        }
        let mut best = cands.clone();
        best.sort_by_key(|c| {
            let same = c.parent().map(|p| p == from_dir).unwrap_or(false);
            (!same, c.components().count(), rel_to_string(c))
        });
        best.into_iter().next()
    }

    /// What a link target names, **exactly**: no file, one file, or several (the name of more than one file, or an alias
    /// that more than one note has). [`Vault::resolve`] picks the nearest of several; a caller that must not guess
    /// which file leaves the computer (CHAT-524) asks this instead. The rules of finding are `resolve`'s.
    pub fn resolve_exactly(&self, target: &str, from: Option<&Path>) -> Lookup {
        let target = target.trim();
        if target.is_empty() {
            return Lookup::Missing;
        }
        if !target.contains('/') {
            return match self.named(&name_key(target)) {
                None => Lookup::Missing,
                Some((c, _)) if c.len() == 1 => Lookup::One(c[0].clone()),
                Some((c, _)) => Lookup::Many(c.len()),
            };
        }
        self.resolve(target, from).map_or(Lookup::Missing, Lookup::One)
    }

    /// The library folders of this device, as the global settings have them (MEDIA-014). Nothing in
    /// the index depends on them: whether a link is an outside link follows from its text alone, and
    /// where it points is looked up when it is shown ([`Vault::resolve_media`]).
    pub fn set_libraries(&mut self, libraries: &[Library]) {
        if self.libraries != libraries {
            self.libraries = libraries.to_vec();
        }
    }

    /// The source folders of the vault, as the settings name them (NAV-076, [`crate::source_folders::unlinked_folders`]).
    /// Nothing in the index depends on them; the search snapshot is made again when they change.
    pub fn set_source_folders(&mut self, folders: &[PathBuf]) {
        let folders = folders.to_vec();
        if self.source_folders != folders {
            self.source_folders = folders;
            self.snapshot.clear();
            // the lists made from the vault (the Unlinked notes view) are made again
            self.generation += 1;
        }
    }

    /// Whether [`Vault::set_libraries`] or [`Vault::set_source_folders`] would change something with these.
    pub(crate) fn settings_differ(&self, libraries: &[Library], folders: &[PathBuf]) -> bool {
        self.libraries != libraries || self.source_folders != folders
    }

    /// Whether [`Vault::take_read_failures`] has something to hand out.
    pub(crate) fn has_read_failures(&self) -> bool {
        !self.read_failures.is_empty()
    }

    /// Whether [`Vault::take_touched`] has something to hand out.
    pub(crate) fn has_touched(&self) -> bool {
        !self.touched.is_empty()
    }

    /// The source folders last handed over ([`Vault::set_source_folders`]), vault-relative.
    pub fn source_folders(&self) -> &[PathBuf] {
        &self.source_folders
    }

    /// The library folders of this device (what [`Vault::set_libraries`] was given): the links that
    /// an import or a pick writes are made with them (MEDIA-020).
    pub fn libraries(&self) -> &[Library] {
        &self.libraries
    }

    /// Where a link of a note shows a media file, to be displayed or opened (MEDIA-014, MEDIA-015).
    /// A file of the vault wins (`resolve`), so a link that worked keeps working; otherwise a library
    /// link or a file link to a media file is looked up outside the vault, **asking the disk now**:
    /// for jobs (exports, the vault check) and tests. A frame calls [`Vault::look_media`] instead.
    /// Never use the result to write: an outside path is for the players, the picture loader and
    /// `opener` only (VAULT-018).
    pub fn resolve_media(&self, target: &str, from: Option<&Path>) -> Shown {
        self.shown(target, from, |spot| Shown::Outside(media_outside::resolve(spot, &self.libraries)))
    }

    /// [`Vault::resolve_media`] for a frame (MEDIA-024): an outside file is looked up on a worker and
    /// the answer kept, so the window never waits for its drive; until the first answer the link is
    /// `Shown::Checking`.
    pub fn look_media(&self, ctx: &eframe::egui::Context, target: &str, from: Option<&Path>) -> Shown {
        self.shown(target, from, |spot| match media_outside::look(ctx, spot, &self.libraries) {
            media_outside::Seen::Is(o) => Shown::Outside(o),
            media_outside::Seen::Checking { abs, kind } => Shown::Checking { abs, kind },
        })
    }

    fn shown(&self, target: &str, from: Option<&Path>, outside: impl FnOnce(&media_outside::Spot) -> Shown) -> Shown {
        if let Some(rel) = self.resolve(target, from) {
            return Shown::Vault(rel);
        }
        media_outside::spot(target).map_or(Shown::Nothing, |spot| outside(&spot))
    }

    /// For a link by name that several files share: how many, and the one it opens (LINK-008).
    pub fn ambiguity(&self, target: &str, from: Option<&Path>) -> Option<(usize, PathBuf)> {
        let t = target.trim();
        if t.is_empty() || t.contains('/') {
            return None;
        }
        let n = self.named(&name_key(t))?.0.len();
        if n < 2 {
            return None;
        }
        Some((n, self.resolve(t, from)?))
    }

    /// Files a red path link might have meant: those whose name is the link's last part
    /// (LINK-012). Empty for links that resolve or are not paths.
    pub fn fix_candidates(&self, target: &str, from: Option<&Path>) -> Vec<PathBuf> {
        let t = target.trim();
        // an outside link is no vault path (MEDIA-016)
        if !t.contains('/') || self.resolve(t, from).is_some() || media_outside::spot(t).is_some() {
            return vec![];
        }
        let name = t.rsplit('/').next().unwrap_or(t);
        let mut c = self.name_index.get(&name_key(name)).cloned().unwrap_or_default();
        c.sort_by_cached_key(|p| sort_key(p));
        c
    }

    /// Extra line for a link's tooltip: the name is shared (LINK-008), or a red path link has
    /// several possible targets (LINK-012).
    pub fn link_hint(&self, target: &str, from: Option<&Path>) -> Option<String> {
        let what = |paths: &[PathBuf]| if paths.iter().all(|p| self.file(p).map(|f| f.kind == FileKind::Note).unwrap_or(false)) { "notes" } else { "files" };
        if let Some((n, opens)) = self.ambiguity(target, from) {
            let (all, by_alias) = self.named(&name_key(target.trim())).map(|(c, a)| (c.clone(), a)).unwrap_or_default();
            let shown = self.file(&opens).map(|f| markdown::strip_md_ext(&rel_to_string(&f.rel)).to_string()).unwrap_or_default();
            if by_alias {
                return Some(format!("{n} notes have the alias “{}” – opens {shown}", target.trim()));
            }
            return Some(format!("{n} {} are called “{}” – opens {shown}", what(&all), target.trim()));
        }
        let c = self.fix_candidates(target, from);
        if c.len() > 1 {
            let name = target.trim().rsplit('/').next().unwrap_or("");
            return Some(format!("Nothing at this path; {} {} are called “{name}” – pick one with “Fix link” in Outgoing links", c.len(), what(&c)));
        }
        None
    }

    /// Whether a link is not red: it reaches a file of the vault, or it is an outside link
    /// (MEDIA-016), which never makes a note even when its file is not there.
    pub fn exists(&self, target: &str, from: Option<&Path>) -> bool {
        self.resolve(target, from).is_some() || media_outside::spot(target).is_some()
    }

    /// Notes and drawings linking to `rel`: (source, [(line number, line text)]). For a drawing
    /// the line is the text of the element with the link.
    pub fn backlinks(&self, rel: &Path) -> Vec<(PathBuf, Vec<(usize, String)>)> {
        self.backlinks_among(rel, self.visible_linkers())
    }

    /// The files of `linkers` that link to `rel`, with the lines of their text that do: [`Vault::backlinks`] over the notes and drawings, [`Vault::backlinks_shown`] with the diagrams.
    fn backlinks_among<'a>(&self, rel: &Path, linkers: impl Iterator<Item = (&'a PathBuf, &'a NoteIndex)>) -> Vec<(PathBuf, Vec<(usize, String)>)> {
        let mut out = Vec::new();
        for (src, n) in linkers {
            let mut lines = Vec::new();
            for (l, r) in n.links.iter().zip(n.resolved.iter()) {
                if r.as_deref() == Some(rel) && src != rel {
                    let line_no = n.text[..l.range.start].matches('\n').count();
                    let line = n.text.lines().nth(line_no).unwrap_or("").trim().to_string();
                    if !lines.iter().any(|(ln, _)| *ln == line_no) {
                        lines.push((line_no, line));
                    }
                }
            }
            if !lines.is_empty() {
                out.push((src.clone(), lines));
            }
        }
        out.sort_by_cached_key(|(p, _)| sort_key(p));
        out
    }

    /// What the notes that `pick(path, text)` chooses link to, by the link index (not the files' folders): how the guards of
    /// ADDON-036 find a media file that a private note links, wherever it lies.
    pub fn linked_by(&self, pick: &dyn Fn(&Path, &str) -> bool) -> std::collections::BTreeSet<PathBuf> {
        let mut out = std::collections::BTreeSet::new();
        for (src, n) in self.notes.iter().filter(|(p, _)| !self.is_shadow_copy(p)) {
            if pick(src, &n.text) {
                out.extend(n.resolved.iter().flatten().filter(|r| *r != src).cloned());
            }
        }
        out
    }

    /// Outgoing links of a note or drawing: (display text, target, resolved path). Links to media
    /// outside the vault are not here, they are [`Vault::outgoing_outside`] (MEDIA-016).
    pub fn outgoing(&self, rel: &Path) -> Vec<(String, String, Option<PathBuf>)> {
        self.outgoing_links(rel).into_iter().filter(|(l, r)| r.is_some() || !l.is_outside()).map(|(l, r)| (l.display(), l.target.clone(), r)).collect()
    }

    /// The links of a note or drawing to media outside the vault (MEDIA-016): (display text, target).
    pub fn outgoing_outside(&self, rel: &Path) -> Vec<(String, String)> {
        self.outgoing_links(rel).into_iter().filter(|(l, r)| r.is_none() && l.is_outside()).map(|(l, _)| (l.display(), l.target.clone())).collect()
    }

    /// The links of the note `rel`, whose text is `text`, to media outside the vault (MEDIA-021): each
    /// target once, as written, in the order of the text. A link that a file of the vault answers
    /// to is not one (MEDIA-014).
    pub fn outside_targets(&self, text: &str, rel: &Path) -> Vec<String> {
        self.outside_among(markdown::find_links(text).iter().map(|l| l.target.as_str()), rel)
    }

    /// The outside targets among `targets` (the links of `rel`), each once: [`Vault::outside_targets`]
    /// for a list that is not a text, such as the pictures of a drawing (MEDIA-031).
    pub fn outside_among<'a>(&self, targets: impl Iterator<Item = &'a str>, rel: &Path) -> Vec<String> {
        let mut seen = HashSet::new();
        targets.filter(|t| media_outside::spot(t).is_some() && self.resolve(t, Some(rel)).is_none() && seen.insert(*t)).map(str::to_string).collect()
    }

    /// Every outside link of the vault, from the index (no file system access): for the background
    /// jobs that look the files up (MEDIA-022). A link that a file of the vault answers to is not one.
    pub fn outside_links(&self) -> crate::media::linked::Links {
        let mut paths: Vec<&PathBuf> = self.notes.keys().chain(self.drawings.keys()).collect();
        paths.sort_by_cached_key(|p| sort_key(p));
        let mut links = Vec::new();
        for rel in paths {
            let Some(n) = self.notes.get(rel).map(|n| &**n).or_else(|| self.drawings.get(rel)) else { continue };
            let mut seen = HashSet::new();
            links.extend(n.links.iter().zip(&n.resolved).filter(|(l, r)| r.is_none() && l.is_outside() && seen.insert(l.target.as_str())).map(|(l, _)| (rel.clone(), l.target.clone())));
        }
        crate::media::linked::Links { links, libraries: self.libraries.clone() }
    }

    /// The links of a note or drawing, each target once, with what it resolves to.
    fn outgoing_links(&self, rel: &Path) -> Vec<(&LinkSpan, Option<PathBuf>)> {
        let Some(n) = self.notes.get(rel).map(|n| &**n).or_else(|| self.drawings.get(rel)).or_else(|| self.diagram_index(rel)) else { return vec![] };
        let mut seen = HashSet::new();
        n.links.iter().zip(n.resolved.iter()).filter(|(l, _)| !l.target.is_empty() && seen.insert(name_key(&l.target))).map(|(l, r)| (l, r.clone())).collect()
    }

    /// Do the tasks of the note `rel` count (TASK-008)? Not those of a conflict copy with an original (NET-015) and not those of a
    /// note below a template folder ([`TEMPLATE_FOLDERS`]): they are placeholders, no to-dos.
    fn tasks_count(&self, rel: &Path) -> bool {
        !self.is_shadow_copy(rel) && !in_template_folder(rel)
    }

    /// Every task in every note, sorted by note path.
    pub fn all_tasks(&self) -> Vec<(PathBuf, Task)> {
        let mut notes: Vec<(String, &PathBuf, &NoteIndex)> = self.notes.iter().filter(|(p, n)| !n.tasks.is_empty() && self.tasks_count(p)).map(|(p, n)| (sort_key(p), p, &**n)).collect();
        notes.sort_by(|a, b| a.0.cmp(&b.0));
        let mut out = Vec::with_capacity(notes.iter().map(|n| n.2.tasks.len()).sum());
        for (_, p, n) in notes {
            let first = out.len();
            out.extend(n.tasks.iter().map(|t| (p.clone(), t.clone())));
            out[first..].sort_by_key(|(_, t): &(PathBuf, Task)| t.line);
        }
        out
    }

    /// How many tasks of the note `rel` are open (TASK-007); none for a file that is no note and for a shadow copy and a template, as in
    /// [`Vault::all_tasks`] (PERF-032).
    pub fn open_tasks_in(&self, rel: &Path) -> usize {
        match self.notes.get(rel).filter(|_| self.tasks_count(rel)) {
            Some(n) => count_open_tasks(n),
            None => 0,
        }
    }

    /// How many tasks of the vault are open, leaving out the note `skip`: the number [`Vault::all_tasks`] gives, counted without
    /// making the list (PERF-032).
    pub fn open_tasks_outside(&self, skip: Option<&Path>) -> usize {
        self.notes.iter().filter(|(p, n)| !n.tasks.is_empty() && Some(p.as_path()) != skip && self.tasks_count(p)).map(|(_, n)| count_open_tasks(n)).sum()
    }

    /// The tags of the note `rel`, sorted, once each; none for a file that is no note (LINK-058).
    pub fn tags_of(&self, rel: &Path) -> &[String] {
        self.notes.get(rel).map(|n| n.tags.as_slice()).unwrap_or_default()
    }

    pub fn all_tags(&self) -> Vec<(String, usize)> {
        let mut m: HashMap<String, usize> = HashMap::new();
        for n in self.notes.iter().filter(|(p, _)| !self.is_shadow_copy(p)).map(|(_, n)| n) {
            for t in &n.tags {
                *m.entry(t.clone()).or_default() += 1;
            }
        }
        let mut v: Vec<_> = m.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v
    }

    /// The path of a new note called `name` (may contain folders) inside `folder`, see [`new_note_path_in`], with the file name (extension and a number included) cut to
    /// `max_bytes`: 127 for names Shale makes itself (VAULT-027).
    pub fn new_note_path_max(&self, folder: &Path, name: &str, max_bytes: usize) -> PathBuf {
        new_note_path_in(&self.root, folder, name, max_bytes)
    }

    /// Create a file with content; makes parent folders. Never replaces an existing file
    /// (`AlreadyExists`). Returns its relative path.
    pub fn create_file(&mut self, tree: &TreeGuard, rel: &Path, content: &str) -> io::Result<PathBuf> {
        tree.covers(&self.root)?;
        let abs = self.abs_checked(rel)?;
        if let Some(p) = abs.parent() {
            fsutil::make_dirs_in(&self.root, p)?;
        }
        let content = new_note_text(rel, content)?;
        fsutil::create_new(&abs, content.as_bytes())?;
        self.rescan();
        Ok(rel.to_path_buf())
    }

    /// A new file with the text exactly as it is, never over an existing one (`AlreadyExists`): the text of an open note that gets a new file (VAULT-078), so
    /// no date is taken from it or added to it. Only the owner may read it (mode 0600): what the note was cannot be told from its text or path, so it may be
    /// one that was private (a saved chat, SEC-048).
    pub(crate) fn create_file_as_is(&mut self, tree: &TreeGuard, rel: &Path, text: &str) -> io::Result<()> {
        tree.covers(&self.root)?;
        let abs = self.abs_checked(rel)?;
        check_note_text(text)?;
        fsutil::create_new_private(&abs, text.as_bytes())?;
        self.rescan();
        Ok(())
    }

    /// [`Vault::create_file_as_is`] for bytes that are no note: a text file in its own encoding, a diagram (VAULT-078).
    pub(crate) fn create_bytes_private(&mut self, tree: &TreeGuard, rel: &Path, bytes: &[u8]) -> io::Result<()> {
        tree.covers(&self.root)?;
        fsutil::create_new_private(&self.abs_checked(rel)?, bytes)?;
        self.rescan();
        Ok(())
    }

    /// [`Vault::create_file`] for a note that only the owner may read (mode 0600, SEC-048): a saved
    /// chat holds decrypted messages.
    pub fn create_file_private(&mut self, tree: &TreeGuard, rel: &Path, content: &str) -> io::Result<PathBuf> {
        tree.covers(&self.root)?;
        let abs = self.abs_checked(rel)?;
        if let Some(p) = abs.parent() {
            fsutil::make_dirs_in(&self.root, p)?;
        }
        let content = new_note_text(rel, content)?;
        fsutil::create_new_private(&abs, content.as_bytes())?;
        self.rescan();
        Ok(rel.to_path_buf())
    }

    pub fn create_folder(&mut self, tree: &TreeGuard, rel: &VaultPath) -> io::Result<()> {
        tree.covers(&self.root)?;
        write_path(&self.root, &self.abs(rel.as_path()))?;
        fsutil::make_dirs_in(&self.root, &self.abs(rel.as_path()))?;
        self.rescan();
        Ok(())
    }

    /// Save a buffer (a note, or a drawing's file text) whose last known disk content was `base`
    /// (DATA-003, DATA-008). The file is read first:
    /// - it can't be read (invalid UTF-8 is fine for the check, a permission error is not): an
    ///   error, nothing is written, so bytes Shale could not read are never replaced;
    /// - it is missing, unchanged since `base`, or already holds `text`: the text is written;
    /// - it was changed by another program: the buffer goes to a conflict copy next to it, the
    ///   other version stays at the path (`Saved::Conflict`), nothing is overwritten.
    ///
    /// The index follows for notes. (Another program can still write between the check and the
    /// rename; that window is microseconds, and the loser is then a conflict at the next save.)
    pub fn save_checked(&mut self, tree: &TreeGuard, rel: &Path, text: &str, base: Stamp) -> io::Result<Saved> {
        self.save_checked_as(tree, rel, text, base, false)
    }

    /// [`Vault::save_checked`] for the save of the person's own open buffer of the note `rel` (autosave, save, the save after an edit of the buffer): the one writer that is not
    /// refused for a note whose file Shale's reading failed on. The text the person typed is theirs and is never held back for what the parser did with it (DATA-034,
    /// #1506); the conflict check still comes first, so a buffer that is not the file's text (`base`) goes to a conflict copy and the file is not written. Any other
    /// writer is refused for such a note.
    pub fn save_buffer(&mut self, tree: &TreeGuard, rel: &Path, text: &str, base: Stamp) -> io::Result<Saved> {
        self.save_checked_as(tree, rel, text, base, true)
    }

    fn save_checked_as(&mut self, tree: &TreeGuard, rel: &Path, text: &str, base: Stamp, own_buffer: bool) -> io::Result<Saved> {
        tree.covers(&self.root)?;
        self.refuse_diagram(rel)?;
        let abs = self.abs_checked(rel)?;
        self.refuse_unplaced(rel, &abs)?;
        let disk = Self::read_disk(&abs)?;
        // a note that is not UTF-8 is written in its own encoding, whoever writes it: the stamps of a note are over its text, which has no byte
        // order mark (EDIT-315, #1479)
        let is_note = kind_of(rel) == FileKind::Note;
        let single = self.note_charset(rel);
        let disk_text = disk.as_deref().and_then(|b| disk_note_text(b, single, is_note));
        // (the person's own buffer is never refused: when it is not the text of the file, the conflict check below writes a conflict copy and never the file)
        if let Some(on_disk) = disk_text.as_deref().filter(|_| !own_buffer) {
            self.refuse_failed_read(rel, on_disk)?;
        }
        let form = if is_note { write_form(self.notes.get(rel).and_then(|n| n.form), disk.as_deref()) } else { None };
        // a file that is no note is written as it is: only the text of a note is checked for a NUL (#1487)
        let mine = || encode_saved(is_note, text, form);
        if let Some(conflict) = self.check_conflict(tree, rel, (disk.as_deref(), disk_text.as_deref()), text, &mine, base)? {
            return Ok(conflict);
        }
        // a note gets `created:` once and `modified:` when its body changed (VAULT-045, VAULT-046)
        let stamped = (kind_of(rel) == FileKind::Note && (disk.is_none() || disk_text.is_some())).then(|| crate::note_props::stamp(rel, text, disk_text.as_deref(), crate::time::now())).flatten();
        let text = stamped.as_deref().unwrap_or(text);
        let bytes = encode_saved(is_note, text, form)?;
        let decode = |b: &[u8]| disk_note_text(b, single, is_note).map(std::borrow::Cow::into_owned);
        self.keep_outside(tree, rel, disk.as_deref(), &bytes)?;
        if let Some(conflict) = self.write_checked(tree, rel, &abs, disk.as_deref(), &bytes, &decode)? {
            return Ok(conflict);
        }
        self.still_there(tree, rel, &abs, Stamp::of(text))?;
        self.index_written(rel, text);
        if is_note {
            self.set_note_form(rel, form);
        }
        Ok(Saved::Written(Stamp::of(text)))
    }

    /// Convert the note `rel` that is not UTF-8 to UTF-8 (the person's click on the banner, DATA-008, EDIT-315): `text` is written as UTF-8 through the safe
    /// write after the original bytes were put in the trash. Nothing is written when the file is not what `base` (the stamp of its text when it was
    /// opened or saved) says. The trash path of the original.
    pub fn convert_note_to_utf8(&mut self, tree: &TreeGuard, rel: &Path, text: &str, base: Stamp) -> io::Result<PathBuf> {
        tree.covers(&self.root)?;
        let abs = self.abs_checked(rel)?;
        let bytes = fsutil::read(&abs)?;
        let (on_disk, form) = decode_note(bytes.clone()).map_err(|why| io::Error::new(io::ErrorKind::InvalidData, why))?;
        let Some(NoteForm::Single(set)) = form else { return Err(io::Error::other("it is UTF-8 already")) };
        self.refuse_failed_read(rel, &on_disk)?;
        if Stamp::of(&on_disk) != base {
            return Err(io::Error::other("it was changed on disk since it was opened"));
        }
        let kept = self.trash_bytes(tree, rel, &format!("original, {}", set.name()), &bytes)?;
        // replaced only if the file still holds the bytes that were read (#1430); when it does not, or the write fails, the note is as it was and
        // the copy just put in the trash is not needed (a retry would make another)
        match replace_note_file(tree, &self.root, rel, &bytes, text, None) {
            Ok(NoteWrite::Written) => {}
            Ok(NoteWrite::Changed) => {
                // their version is at the path, and the original was never replaced by us: the copy is not needed
                let _ = std::fs::remove_file(self.abs(&kept));
                return Err(io::Error::other("it was changed on disk since it was opened"));
            }
            Err(e) => return Err(self.settle_trash_copy(&kept, &abs, &bytes, e)),
        }
        // (the form first: what is in the file is UTF-8 now, and `index_written` reads it in the form of the index)
        self.set_note_form(rel, None);
        self.index_written(rel, text);
        Ok(kept)
    }

    /// The single-byte set the note `rel` is in when it is not UTF-8 (`None`: UTF-8, or not a note).
    pub fn note_charset(&self, rel: &Path) -> Option<Charset> {
        self.notes.get(rel).and_then(|n| n.form).and_then(NoteForm::single)
    }

    /// Keep the form of the note `rel` in the index as the file now has it, beside a write that [`Vault::index_written`] follows (it takes the text only).
    fn set_note_form(&mut self, rel: &Path, form: Option<NoteForm>) {
        if let Some(n) = self.notes.get_mut(rel).filter(|n| n.form != form) {
            Arc::make_mut(n).form = form;
        }
    }

    /// [`Vault::save_checked`] for a file that is not UTF-8 text or whose bytes are the person's own (a text file in another
    /// encoding, EDIT-315): the same check against `base`, the same conflict copy and the same safe write, with `bytes` written as they
    /// are and no note's stamp.
    pub fn save_bytes_checked(&mut self, tree: &TreeGuard, rel: &Path, bytes: &[u8], base: Stamp) -> io::Result<Saved> {
        self.save_bytes_keeping(tree, rel, bytes, base, None).map(|(saved, _)| saved)
    }

    /// [`Vault::save_bytes_checked`] that first puts the bytes on disk in the trash under the label `keep` (“Name (label).ext”), after the conflict
    /// check and before the write: the file that a conversion of its encoding is about to replace (EDIT-315, DATA-008). When the trash fails nothing
    /// is written. There is nothing to keep when the file is not there or holds the bytes already. The trash path of the original comes with it.
    pub fn save_bytes_keeping(&mut self, tree: &TreeGuard, rel: &Path, bytes: &[u8], base: Stamp, keep: Option<&str>) -> io::Result<(Saved, Option<PathBuf>)> {
        tree.covers(&self.root)?;
        let abs = self.abs_checked(rel)?;
        self.refuse_unplaced(rel, &abs)?;
        let disk = Self::read_disk(&abs)?;
        if let Some(on_disk) = disk.as_deref().and_then(|b| std::str::from_utf8(b).ok()) {
            self.refuse_failed_read(rel, on_disk)?;
        }
        if let Some(conflict) = self.check_conflict(tree, rel, (disk.as_deref(), None), "", &|| Ok(std::borrow::Cow::Borrowed(bytes)), base)? {
            return Ok((conflict, None));
        }
        let kept = match (keep, disk.as_deref()) {
            (Some(label), Some(on_disk)) if on_disk != bytes => Some(self.trash_bytes(tree, rel, label, on_disk)?),
            _ => None,
        };
        // the copy of `keep` holds the very bytes a mark asks for: no second one (DATA-047). The mark goes only once the write is done, since
        // the copy of `keep` is removed again when it is not
        if kept.is_none() {
            self.keep_outside(tree, rel, disk.as_deref(), bytes)?;
        }
        match self.write_checked(tree, rel, &abs, disk.as_deref(), bytes, &|_| None) {
            Ok(None) => {
                // (the copy of `keep` stays when this fails: the file it holds may be nowhere else)
                self.still_there(tree, rel, &abs, Stamp::of_bytes(bytes))?;
                if kept.is_some() {
                    self.outside.kept(rel);
                }
            }
            Ok(Some(conflict)) => {
                // another program saved in the same moment: nothing was written, the copy of the original is not needed
                if let Some(copy) = &kept {
                    let _ = std::fs::remove_file(self.abs(copy));
                }
                return Ok((conflict, None));
            }
            Err(e) => {
                // the write is atomic before the exchange, so the original is then still in place: the copy just made is not needed, and a retry would
                // make another. An error after the exchange (a look at what came out, the exchange back) leaves our text at the path: the copy stays
                return Err(match (&kept, disk.as_deref()) {
                    (Some(copy), Some(original)) => self.settle_trash_copy(copy, &abs, original, e),
                    _ => e,
                });
            }
        }
        self.index_written(rel, std::str::from_utf8(bytes).unwrap_or_default());
        Ok((Saved::Written(Stamp::of_bytes(bytes)), kept))
    }

    /// Keep the version of `rel` that another program wrote, before a checked save writes `bytes` over it (DATA-047): `disk` is what the file
    /// holds now. It goes to the trash, without a word; when the trash cannot take it, to a conflict copy beside the file, which the window
    /// tells ([`outside::OutsideVersions::take_copies`]). An error: no file could be made, and nothing was replaced. A file that is not marked
    /// costs one look into the set.
    fn keep_outside(&mut self, tree: &TreeGuard, rel: &Path, disk: Option<&[u8]>, bytes: &[u8]) -> io::Result<()> {
        if !self.outside.is_marked(rel) {
            return Ok(());
        }
        #[cfg(test)]
        outside::KEEP_WORK.with(|n| n.set(n.get() + 1));
        // (not there, or the save changes nothing: the version is where it was, and so is the mark)
        let Some(on_disk) = disk.filter(|d| *d != bytes) else { return Ok(()) };
        let Err(trash) = self.trash_bytes(tree, rel, "from another program", on_disk) else {
            self.outside.kept(rel);
            return Ok(());
        };
        let copy = write_conflict_copy(tree, &self.root, rel, on_disk)
            .map_err(|copy| io::Error::new(copy.kind(), format!("the version another program wrote could be kept neither in the trash ({trash}) nor as a copy beside the file ({copy}), so nothing was replaced")))?;
        self.outside.told_later(rel, copy);
        self.outside.kept(rel);
        self.rescan();
        Ok(())
    }

    /// A write of the note at `abs` failed after the bytes `original` of it were copied to the trash as `kept`: the copy is removed only when the file
    /// still reads as exactly `original` (nothing was replaced, a retry would make another copy). Else it stays, it may be the only visible original (an
    /// error after the exchange leaves our text at the path), and the error says where it is.
    fn settle_trash_copy(&self, kept: &Path, abs: &Path, original: &[u8], e: io::Error) -> io::Error {
        if fsutil::read(abs).is_ok_and(|now| now == original) {
            let _ = std::fs::remove_file(self.abs(kept));
            return e;
        }
        io::Error::new(e.kind(), format!("{e}; the original is kept in the trash as {}", kept.display()))
    }

    /// The bytes of the file at `abs`, or `None` when it is not there.
    fn read_disk(abs: &Path) -> io::Result<Option<Vec<u8>>> {
        match fsutil::read(abs) {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// A file changed by another program since `base` (and not already holding what is being saved) is a conflict: what is saved goes to a
    /// copy. `disk` is the file's bytes and its text when it has one (stamped over the text, else over the bytes); `mine` is the text being
    /// saved and its bytes.
    fn check_conflict<'a>(&mut self, tree: &TreeGuard, rel: &Path, disk: (Option<&[u8]>, Option<&str>), text: &str, mine: &dyn Fn() -> io::Result<std::borrow::Cow<'a, [u8]>>, base: Stamp) -> io::Result<Option<Saved>> {
        let (Some(on_disk), disk_text) = disk else { return Ok(None) };
        let (stamp, same) = match disk_text {
            Some(t) => (Stamp::of(t), t == text),
            None => (Stamp::of_bytes(on_disk), on_disk == &*mine()?),
        };
        if stamp == base || same || self.outside.is_own_unsure(rel, stamp) {
            return Ok(None);
        }
        let copy = write_conflict_copy(tree, &self.root, rel, &mine()?)?;
        let theirs = disk_text.map(str::to_string).ok_or_else(|| unreadable_reason(rel, on_disk));
        self.rescan();
        Ok(Some(Saved::Conflict { copy, theirs }))
    }

    /// The second look of a checked save, once the file is written (DATA-050, DATA-064): the vault folder, or a drive inside it, may have gone between the
    /// first look and the write, which then went to the disk underneath. Then the save does not count: the buffer stays unsaved with its base as it was,
    /// and the error says where the text went. The written file is never removed. `stamp` is remembered, so that the next save takes it for Shale's own.
    fn still_there(&self, tree: &TreeGuard, rel: &Path, abs: &Path, stamp: Stamp) -> io::Result<()> {
        #[cfg(test)]
        if let Some(between) = AFTER_WRITE.with(std::cell::Cell::take) {
            between(&self.root);
        }
        if let Err(why) = tree.covers(&self.root).and_then(|()| crate::git::drives::refuse_write(&self.root, abs)) {
            self.outside.wrote_unsure(rel, stamp);
            // (a new error, not the one of the look: it must be shown, DATA-050)
            let told = format!("the text was written to {}, but the folder went while it was written, so it counts as unsaved and stays in the window ({why})", abs.display());
            return Err(io::Error::other(told));
        }
        self.outside.settled(rel);
        Ok(())
    }

    /// The safe write of a checked save, unless the file already holds `bytes`: the file is replaced only if it still is what `disk` says (it
    /// was read for the check): `fsutil::replace_if_unchanged_in` exchanges the two files and looks at what came out, so a program that
    /// wrote between the check and the replace loses nothing (DATA-003, #1398). When it did, the text goes to a conflict copy like in
    /// [`Vault::check_conflict`] and the answer is that conflict; `decode` makes the text of the other version, if it has one.
    fn write_checked(&mut self, tree: &TreeGuard, rel: &Path, abs: &Path, disk: Option<&[u8]>, bytes: &[u8], decode: &dyn Fn(&[u8]) -> Option<String>) -> io::Result<Option<Saved>> {
        if disk == Some(bytes) {
            return Ok(None);
        }
        if let Some(p) = abs.parent() {
            fsutil::make_dirs_in(&self.root, p)?;
        }
        match fsutil::replace_if_unchanged_in(&self.root, abs, disk, bytes)? {
            fsutil::Replaced::Done => Ok(None),
            replaced => {
                // a version of another program may sit in a hidden file: no step below may fail without the error saying where it is
                let hidden = hidden_version(&replaced);
                let copy = write_conflict_copy(tree, &self.root, rel, bytes).map_err(|e| said_hidden(&hidden, e))?;
                settle_replaced(&self.root, rel, abs, replaced, bytes)?;
                let theirs = match Self::read_disk(abs)? {
                    Some(b) => decode(&b).ok_or_else(|| unreadable_reason(rel, &b)),
                    None => Err("it was deleted".to_string()),
                };
                self.rescan();
                Ok(Some(Saved::Conflict { copy, theirs }))
            }
        }
    }

    /// Change a note that has no open buffer: `f` gets the text on disk (read now, not from the
    /// index) and returns the new text, or `None` for no change. A note that can't be read is
    /// an error and stays as it is. Returns whether the file changed.
    ///
    /// The note is replaced only if it still holds the bytes that were read ([`replace_note_file`]): when another program saved in between, its version
    /// stays, the note is read again and `f` is applied to the **new** text, at most [`NOTE_TRIES`] times in all; then the answer is an error, and
    /// nothing was written. So `f` may run more than once and must make its answer from the text it is given, with no state left from an earlier run.
    /// A note deleted meanwhile is an error too and is not made again (DATA-003, #1430).
    pub fn edit_note(&mut self, tree: &TreeGuard, rel: &Path, mut f: impl FnMut(&str) -> Option<String>) -> io::Result<bool> {
        tree.covers(&self.root)?;
        self.refuse_diagram(rel)?;
        let abs = self.abs_checked(rel)?;
        for _ in 0..NOTE_TRIES {
            let read = read_note_bytes(&abs)?;
            self.refuse_failed_read(rel, &read.text)?;
            let Some(new) = f(&read.text) else { return Ok(false) };
            if new == read.text {
                return Ok(false);
            }
            if replace_note_file(tree, &self.root, rel, &read.bytes, &new, read.form)? == NoteWrite::Written {
                self.index_written(rel, &new);
                self.set_note_form(rel, read.form);
                return Ok(true);
            }
        }
        Err(io::Error::other("it was changed by another program meanwhile"))
    }

    /// The guard of every writer of an existing note (DATA-034, #1506): an error, in words, when the file `rel` holds `on_disk` as its text and Shale's reading failed on exactly
    /// that text. The guards of a note that cannot be decoded rely on the read failing; for this note the read succeeds, so this is the one that stops the write. The save of
    /// the person's own open buffer ([`Vault::save_buffer`]) does not come here: it never writes over a file but by the conflict check.
    /// Moving or renaming the file stays allowed (the bytes do not change), and so does a file replaced from outside: its stamp changes and it is read again.
    fn refuse_failed_read(&self, rel: &Path, on_disk: &str) -> io::Result<()> {
        if self.notes.get(rel).is_some_and(|n| n.failed_on(Stamp::of(on_disk))) {
            return self.failed_texts.refuse(&rel_to_string(rel), on_disk).map_err(io::Error::other);
        }
        Ok(())
    }

    /// A buffer of which nobody knows where the file went is not written while there is no file at its path: the save would make a second
    /// one. A file that is there is saved to as any other, with the conflict check.
    fn refuse_unplaced(&self, rel: &Path, abs: &Path) -> io::Result<()> {
        if self.unplaced.contains(rel) && abs.symlink_metadata().is_err() {
            return Err(io::Error::other(crate::i18n::tr_args("move-job-unplaced", &[("name", rel_to_string(rel).as_str())])));
        }
        Ok(())
    }

    /// Keep the index in step with a note just written (so the write is not seen as an outside change, DATA-002). The public form of what
    /// every write of the vault does, for a note another thread wrote and tells the window about (EXT-118): `text` is what is on disk.
    pub fn index_written(&mut self, rel: &Path, text: &str) {
        match kind_of(rel) {
            FileKind::Note => {}
            // a text file has no index of its text, but its modified time moves: a `.bib` is read again (JOB-039, EDIT-315)
            FileKind::Text => return self.refresh_times(rel),
            _ => return,
        }
        // a note that was written and then moved away before this was heard of gets no entry at the old path (VAULT-077)
        if !self.notes.contains_key(rel) && !self.abs(rel).is_file() {
            return;
        }
        // the stamp first, then the file: a write of another program between the two gives no stamp (the next scan reads the file) or an old
        // one, never a new one beside our text (DATA-002, #1900)
        let (abs, single) = (self.abs(rel), self.note_charset(rel));
        let holds = |b: Vec<u8>| disk_note_text(&b, single, true).is_some_and(|on_disk| on_disk == text);
        let mtime = FileStamp::of(&abs).filter(|_| fsutil::read(&abs).is_ok_and(holds));
        self.touched.insert(rel.to_path_buf());
        self.set_note_text(rel, text);
        self.snapshot.clear();
        self.refresh_times(rel);
        if let Some(n) = self.notes.get_mut(rel).map(Arc::make_mut) {
            n.mtime = mtime;
            // (a text that Shale's reading failed on stays an unreadable note: its entry has no text, and the buffer that holds it must not take it, DATA-034)
            if n.parse_failed.is_none() {
                n.unreadable = None;
            }
        }
    }

    /// Take the times of the note `rel` just written, and of the folder it lies in, from the file
    /// system, as the walk of a scan would (NET-023): the file tree, bases and boards sort and show
    /// them, and the scan that followed an own save used to refresh them. Nothing for a file that is
    /// not in the file list yet (a scan lists it). The generation moves only when a time changed, and
    /// as a change that alters no link, name or alias ([`Vault::index_epoch`] stays).
    fn refresh_times(&mut self, rel: &Path) {
        let mut changed = false;
        if let Some(&i) = self.file_pos.get(rel) {
            if let (Some(m), Some(entry)) = (fs::metadata(self.abs(rel)).ok(), self.files.get_mut(i)) {
                let modified = m.modified().ok();
                let created = m.created().ok().or(modified);
                changed |= (entry.created, entry.modified) != (created, modified);
                (entry.created, entry.modified) = (created, modified);
            }
        }
        if let Some(parent) = rel.parent().filter(|p| !p.as_os_str().is_empty()) {
            if let (Some(m), Some(times)) = (fs::metadata(self.root.join(parent)).ok(), self.folder_times.get_mut(parent)) {
                let modified = m.modified().ok();
                let now = (m.created().ok().or(modified), modified);
                changed |= *times != now;
                *times = now;
            }
        }
        if changed {
            self.bump_for(rel);
            self.plain_edits += 1;
            self.time_changes += 1;
        }
    }

    /// Whether the note at `abs` (a path the file watcher named) is in the file list and on disk
    /// exactly as the index holds it: the same [`FileStamp`] the scan compares (modification time,
    /// size, inode, change time), so the scan would find nothing to read in it (NET-023). False for
    /// everything else: a file that is gone, replaced or changed, one the index does not know or
    /// could not read, a folder, a path outside the vault. A path is checked as the vault names it
    /// or, when the watcher named it in its canonical form, as that form.
    pub fn note_is_as_indexed(&self, abs: &Path) -> bool {
        let rel = match abs.strip_prefix(&self.root) {
            Ok(rel) => rel.to_path_buf(),
            Err(_) => match self.root.canonicalize().ok().and_then(|root| abs.strip_prefix(root).ok().map(Path::to_path_buf)) {
                Some(rel) => rel,
                None => return false,
            },
        };
        if kind_of(&rel) != FileKind::Note || self.file(&rel).is_none_or(|f| f.kind != FileKind::Note) {
            return false;
        }
        let Some(known) = self.notes.get(&rel).and_then(|n| known_stamp(n)) else { return false };
        FileStamp::of(&self.abs(&rel)) == Some(known)
    }

    /// Move a file or a whole folder into the folder `into` (keeping its name). Links are kept
    /// pointing at what they pointed to (VAULT-015, VAULT-016), in notes and drawings. Returns the
    /// new path and what happened to links elsewhere. The window moves with [`Vault::move_target`] and
    /// [`Vault::rename_journaled`] (VAULT-075), so only tests use this.
    #[cfg(test)]
    pub fn move_into(&mut self, tree: &TreeGuard, from: &Path, into: &Path) -> io::Result<(PathBuf, LinkUpdate)> {
        let to = self.move_target(from, into)?;
        if to == from {
            return Ok((to, LinkUpdate::default()));
        }
        let done = self.relocate(tree, from, &to, true)?;
        Ok((to, done))
    }

    /// Where [`Vault::move_into`] would put `from` (`from` itself when it is in `into` already); an error when it can't go there.
    pub(crate) fn move_target(&self, from: &Path, into: &Path) -> io::Result<PathBuf> {
        let name = from.file_name().ok_or_else(|| io::Error::other("nothing to move"))?;
        let to = into.join(name);
        if to == from {
            return Ok(to);
        }
        if into.starts_with(from) {
            return Err(io::Error::other("a folder can't go into itself"));
        }
        if self.abs(&to).exists() {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("“{}” already has a “{}”", if into.as_os_str().is_empty() { "the vault".into() } else { rel_to_string(into) }, name.to_string_lossy())));
        }
        Ok(to)
    }

    /// Rename a file or folder (`to` is its new vault path). When `update_links`, links in notes
    /// and drawings are kept pointing at what they pointed to (VAULT-013, VAULT-016). Returns the
    /// files whose text was rewritten (notes, drawings and canvases, DRAW-017).
    pub fn rename(&mut self, tree: &TreeGuard, from: &Path, to: &Path, update_links: bool) -> io::Result<LinkUpdate> {
        self.relocate(tree, from, to, update_links)
    }

    /// The one rewrite routine for rename and move (VAULT-016). Before the change, every link
    /// that resolves is noted with the file it points to (after the change: its new place if it
    /// moved). After the change, each link that would now resolve somewhere else is rewritten to
    /// the shortest form that resolves to that file. Links that were red are left alone.
    fn relocate(&mut self, tree: &TreeGuard, from: &Path, to: &Path, update_links: bool) -> io::Result<LinkUpdate> {
        if update_links {
            self.try_unread_again();
        }
        let formulas = self.formulas_of_rename(from, to, update_links);
        self.relocate_with(tree, from, to, update_links, formulas)
    }

    /// [`Vault::relocate`] with the formula SVGs that follow already named: the journal of the move holds the same (VAULT-075).
    fn relocate_with(&mut self, tree: &TreeGuard, from: &Path, to: &Path, update_links: bool, formulas: Vec<FormulaStep>) -> io::Result<LinkUpdate> {
        tree.covers(&self.root)?;
        let is_dir = self.abs(from).is_dir();
        // the diagrams are only read (EXT-363): the ones that point at what moves are noted now and looked at again after, and an entry of a diagram that moves moves with it
        let moved = |p: &Path| moved_path(p, from, to, is_dir);
        let plan = if update_links { self.diagram_plan(&moved) } else { Vec::new() };
        let carried = self.carry_diagrams(&moved);
        let mut done = self.relocate_files(tree, from, to, update_links)?;
        self.restore_diagrams(carried);
        done.diagrams = self.diagram_broken(plan);
        if !formulas.is_empty() {
            self.follow_formulas(tree, formulas, &mut done);
        }
        Ok(done)
    }

    /// The formula SVGs that the rename of `from` to `to` moves along, with the names they get, before anything moved.
    fn formulas_of_rename(&self, from: &Path, to: &Path, update_links: bool) -> Vec<FormulaStep> {
        let is_dir = self.abs(from).is_dir();
        let found = self.formulas_to_follow(&|p| moved_path(p, from, to, is_dir));
        self.name_formulas(found, &|p| moved_path(p, to, from, is_dir).unwrap_or_else(|| p.to_path_buf()), update_links)
    }

    /// The new name of each formula SVG of `found` (VAULT-049): the new note's name while the name is still the one made for the old
    /// note and "update links" is on. `on_disk` says where a path as it is after the change is on disk now.
    fn name_formulas(&self, found: Vec<(PathBuf, PathBuf, PathBuf)>, on_disk: &dyn Fn(&Path) -> PathBuf, update_links: bool) -> Vec<FormulaStep> {
        let mut steps: Vec<FormulaStep> = Vec::new();
        for (svg, old_note, new_note) in found {
            let name = svg.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let dir = svg.parent().unwrap_or(Path::new("")).to_path_buf();
            let taken = |n: &str| {
                let other = dir.join(n);
                let (here, there) = (self.abs(&on_disk(&svg)), self.abs(&on_disk(&other)));
                steps.iter().any(|s| s.to == other) || (there.exists() && !fsutil::is_case_only_rename(&here, &there))
            };
            let new_name = if update_links { crate::media::renamed_formula_name(&name, &old_note, &new_note, taken) } else { None };
            let to = new_name.map_or_else(|| svg.clone(), |n| dir.join(n));
            steps.push(FormulaStep { svg, to, old_note, new_note });
        }
        steps
    }

    /// The formula SVGs (EDIT-145) made in notes that `moved` moves: where each one is
    /// after the change, the note's old path and its new path (VAULT-049). Worked out before the index sees the change.
    fn formulas_to_follow(&self, moved: &dyn Fn(&Path) -> Option<PathBuf>) -> Vec<(PathBuf, PathBuf, PathBuf)> {
        let mut out: Vec<(PathBuf, PathBuf, PathBuf)> = self
            .formulas
            .iter()
            .filter_map(|(svg, f)| {
                let note = PathBuf::from(&f.svg.as_ref()?.source);
                let new = moved(&note).filter(|_| self.notes.contains_key(&note))?;
                Some((moved(svg).unwrap_or_else(|| svg.clone()), note, new))
            })
            .collect();
        out.sort();
        out
    }

    /// Let the formula SVGs of a note that was renamed or moved follow it (VAULT-049): the file gets
    /// its new name (the routine of VAULT-016 rewrites its links) and `source=` names the new note.
    /// A step that fails is reported in `done.formula_failures`; the note's rename stands.
    fn follow_formulas(&mut self, tree: &TreeGuard, plan: Vec<FormulaStep>, done: &mut LinkUpdate) {
        let mut failed = std::mem::take(&mut self.failed_rewrites);
        for FormulaStep { svg, to, old_note, new_note } in plan {
            // nothing is touched of a file that is not what the index says
            let (read, bytes) = match self.formula_with_source(&svg, &old_note, &new_note) {
                Ok(b) => b,
                Err(e) => {
                    done.formula_failures.push((svg, e));
                    continue;
                }
            };
            let mut at = svg.clone();
            if to != svg {
                let target = to;
                match self.relocate_files(tree, &svg, &target, true) {
                    Ok(u) => {
                        for c in u.changed {
                            if !done.changed.contains(&c) {
                                done.changed.push(c);
                            }
                        }
                        if let Some(claims) = &self.claims {
                            claims.renamed(&svg, &target);
                        }
                        at = target;
                    }
                    Err(e) => done.formula_failures.push((svg.clone(), format!("could not be renamed: {e}"))),
                }
                failed.append(&mut self.failed_rewrites);
            }
            match self.write_formula(tree, &at, (&old_note, &new_note), read, bytes) {
                Ok(()) => done.formulas.push(at),
                Err(e) => done.formula_failures.push((at, e)),
            }
        }
        self.failed_rewrites = failed;
        self.rescan();
    }

    /// Replace the formula SVG at `at` (after the relocation) with `bytes` only if it still holds `read`, the bytes `bytes` were made from (#1433). When another
    /// program saved it meanwhile its version stays, it is read again **at the new path** and checked again (it must still be a formula SVG of the note `notes.0`), and
    /// `source=` is applied to the new bytes, at most `NOTE_TRIES` times in all. Changed to something else, deleted, or out of tries: an error (a line of
    /// `formula_failures`), and the file stays as it is.
    fn write_formula(&self, tree: &TreeGuard, at: &Path, notes: (&Path, &Path), mut read: Vec<u8>, mut bytes: Vec<u8>) -> Result<(), String> {
        for _ in 0..NOTE_TRIES {
            match replace_file_bytes(tree, &self.root, at, &read, &bytes) {
                Ok(BytesWrite::Written) => return Ok(()),
                Ok(BytesWrite::Changed { .. }) => (read, bytes) = self.formula_with_source(at, notes.0, notes.1)?,
                Err(e) => return Err(format!("could not be written: {e}")),
            }
        }
        Err("was changed by another program again and again, so it was left as it is".into())
    }

    /// The bytes of the formula SVG at `rel` as they were read, and with `source=` set to the note `new`, when the file still names the note `old`.
    fn formula_with_source(&self, rel: &Path, old: &Path, new: &Path) -> Result<(Vec<u8>, Vec<u8>), String> {
        let bytes = fsutil::read(self.abs(rel)).map_err(|e| format!("could not be read: {e}"))?;
        let Some(f) = crate::math::svg::read(&bytes) else { return Err("is not a formula SVG any more, so it was left as it is".into()) };
        if f.source != rel_to_string(old) {
            return Err("was changed by another program meanwhile, so it was left as it is".into());
        }
        let new_bytes = crate::math::svg::with_source(&bytes, &rel_to_string(new)).ok_or_else(|| "holds no source= that could be changed".to_string())?;
        Ok((bytes, new_bytes))
    }

    /// Point every link to the file `from` at `to`, a copy of it that is in the vault already (ADDON-033): the links
    /// are rewritten with the routine of VAULT-016 exactly as a rename of `from` to `to` would, but no file moves, so
    /// the caller can check the copy first and remove `from` last. Both files must exist; a note that could not be
    /// rewritten is in [`Vault::failed_rewrites`]. `to` has a name of no meaning (a hash), so a link without display
    /// text gets the name of `from` as its text (ADDON-033, [`markdown::replace_target_showing`]); a rename does not.
    pub fn redirect_links(&mut self, tree: &TreeGuard, from: &Path, to: &Path) -> io::Result<LinkUpdate> {
        self.try_unread_again();
        self.relocate_files_as(tree, from, to, true, true)
    }

    /// [`Vault::relocate`] without the formula SVGs of the notes that move (VAULT-049).
    fn relocate_files(&mut self, tree: &TreeGuard, from: &Path, to: &Path, update_links: bool) -> io::Result<LinkUpdate> {
        self.relocate_files_as(tree, from, to, update_links, false)
    }

    /// [`Vault::relocate_files`]; with `copied`, `to` is a copy of the file `from` made already and nothing is renamed
    /// ([`Vault::redirect_links`]).
    fn relocate_files_as(&mut self, tree: &TreeGuard, from: &Path, to: &Path, update_links: bool, copied: bool) -> io::Result<LinkUpdate> {
        self.abs_checked(from)?;
        self.abs_checked(to)?;
        if !copied {
            // a folder around a drive that is away does not move either: the drive would lose its place (DATA-064)
            crate::git::drives::refuse_move(&self.root, &self.abs(from))?;
            crate::git::drives::refuse_move(&self.root, &self.abs(to))?;
        }
        if copied && (!self.abs(from).is_file() || !self.abs(to).is_file()) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "the file and its copy must both be there"));
        }
        // a new letter case of the same name "exists" where letter case is ignored (macOS, Windows)
        if !copied && self.abs(to).exists() && !fsutil::is_case_only_rename(&self.abs(from), &self.abs(to)) {
            // never replace anything (a rename onto an empty folder would succeed otherwise)
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "a file with that name already exists"));
        }
        let is_dir = self.abs(from).is_dir();
        let moved = |p: &Path| moved_path(p, from, to, is_dir);
        let plan = if update_links { self.plan_rewrites(&moved, from.file_stem().and_then(|s| s.to_str())) } else { Vec::new() };
        self.failed_rewrites.clear();
        if !copied {
            if let Some(p) = self.abs(to).parent() {
                fsutil::make_dirs_in(&self.root, p)?;
            }
            fsutil::rename_noreplace(&self.abs(from), &self.abs(to))?;
        }
        self.rescan();
        Ok(self.rewrite_planned(tree, plan, copied.then_some((from, to))))
    }

    /// For every note and drawing: its path after the change, its text, and each link that resolves with the file it
    /// must point to after the change (`moved` gives where a path is after the change, `None` when it stays).
    /// A note that cannot be read is in it without a link, so that it is told (`name`: see [`Vault::unread_linkers`]).
    fn plan_rewrites(&self, moved: &dyn Fn(&Path) -> Option<PathBuf>, name: Option<&str>) -> Vec<RewritePlan> {
        let mut plan: Vec<RewritePlan> = Vec::new();
        for (src, n) in self.linkers() {
            let links: Vec<(LinkSpan, PathBuf)> = n.links.iter().zip(&n.resolved).filter_map(|(l, r)| r.as_ref().map(|r| (l.clone(), moved(r).unwrap_or_else(|| r.clone())))).collect();
            if !links.is_empty() {
                plan.push((moved(src).unwrap_or_else(|| src.clone()), n.text.clone(), links));
            }
        }
        plan.extend(self.unread_linkers(name).map(|src| (moved(src).unwrap_or_else(|| src.clone()), String::new(), Vec::new())));
        plan
    }

    /// The notes and drawings whose links the index does not know because they could not be read, and that may link to what moves (VAULT-081): the
    /// file still cannot be read, or its bytes hold `name`, the name of what moves (with none, any link).
    fn unread_linkers<'a>(&'a self, name: Option<&'a str>) -> impl Iterator<Item = &'a PathBuf> {
        let encoded = name.map(|n| n.replace(' ', "%20"));
        let may_link = move |bytes: &[u8]| match (name, &encoded) {
            (Some(n), Some(e)) => bytes_may_hold(bytes, n) || bytes_may_hold(bytes, e),
            _ => bytes_may_hold(bytes, "[[") || bytes_may_hold(bytes, "]("),
        };
        self.linkers().filter(|(_, n)| n.unreadable.is_some()).map(|(src, _)| src).filter(move |src| fsutil::read(self.abs(src)).map_or(true, |b| may_link(&b)))
    }

    /// Before the links of a move are planned: a file that another program held when it was scanned is tried again (VAULT-081). The folder is
    /// scanned only when one of them can be read now, so a note that is never text costs a rename one read and no scan.
    fn try_unread_again(&mut self) {
        let readable = |src: &Path| match self.notes.contains_key(src) {
            true => scan_note_file(&self.abs(src)).is_ok(),
            false => fsutil::read(self.abs(src)).is_ok(),
        };
        if self.linkers().any(|(src, n)| n.unreadable.is_some() && n.parse_failed.is_none() && readable(src)) {
            self.rescan();
        }
    }

    /// The links of the vault as they are now, to be rewritten after a batch of moves ([`Vault::move_only`],
    /// [`Vault::finish_moves`], ADDON-038): taken before the first file moves.
    pub fn link_snapshot(&self) -> LinkSnapshot {
        LinkSnapshot(self.plan_rewrites(&|_| None, None))
    }

    /// Move the file or folder `from` to `to` on disk, never replacing anything, and touch nothing else: no scan, no link
    /// rewritten, the index stays as it was. The caller ends the batch with [`Vault::finish_moves`] (ADDON-038).
    pub fn move_only(&mut self, tree: &TreeGuard, from: &Path, to: &Path) -> io::Result<()> {
        tree.covers(&self.root)?;
        self.abs_checked(from)?;
        self.abs_checked(to)?;
        crate::git::drives::refuse_move(&self.root, &self.abs(from))?;
        crate::git::drives::refuse_move(&self.root, &self.abs(to))?;
        if self.abs(to).exists() && !fsutil::is_case_only_rename(&self.abs(from), &self.abs(to)) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "a file with that name already exists"));
        }
        if let Some(p) = self.abs(to).parent() {
            fsutil::make_dirs_in(&self.root, p)?;
        }
        fsutil::rename_noreplace(&self.abs(from), &self.abs(to))
    }

    /// End a batch of [`Vault::move_only`] calls: scan the vault once, then rewrite, in one pass with the routine of
    /// VAULT-016, every link of the `snapshot` that pointed at a path of `moves` (from, to) so it points at the new place, and
    /// let the formula SVGs follow their notes (VAULT-049). What a link looked like and where it pointed was noted before the
    /// first move, so this is the same result as one rename after the other with one scan, not one per file (ADDON-038).
    pub fn finish_moves(&mut self, tree: &TreeGuard, mut snapshot: LinkSnapshot, moves: &[(PathBuf, PathBuf)], update_links: bool) -> LinkUpdate {
        let map: HashMap<&Path, &Path> = moves.iter().map(|(f, t)| (f.as_path(), t.as_path())).collect();
        let found = self.formulas_to_follow(&|p| map.get(p).map(|t| t.to_path_buf()));
        let formulas = self.name_formulas(found, &|p| p.to_path_buf(), update_links);
        self.failed_rewrites.clear();
        self.rescan();
        let mut done = if update_links {
            for (src, _, links) in &mut snapshot.0 {
                if let Some(n) = map.get(src.as_path()) {
                    *src = n.to_path_buf();
                }
                for (_, want) in links.iter_mut() {
                    if let Some(n) = map.get(want.as_path()) {
                        *want = n.to_path_buf();
                    }
                }
            }
            self.rewrite_planned(tree, snapshot.0, None)
        } else {
            LinkUpdate::default()
        };
        if !formulas.is_empty() {
            self.follow_formulas(tree, formulas, &mut done);
        }
        done
    }

    /// After an interrupted batch of moves (ADDON-038): rewrite the links that name a path of `done` (from, to) by that old path, so they
    /// point at the file that is at `to` now. A red link names an old place literally (a path from the vault's top, or one relative to
    /// the note's old folder, as the note may have moved too); a link that still resolves to a `from` that is still a file (a copy was made, its
    /// original not removed yet) goes to `to` as well. Two files of one name in different old folders are told apart, which the repair by file name
    /// (LINK-012) cannot do. A pair whose `to` is not a file is left alone (nothing is pointed at a file that is not there). Returns the notes that were
    /// rewritten and those that needed it and could not be (ADDON-042).
    pub fn repair_moved(&mut self, tree: &TreeGuard, done: &[(PathBuf, PathBuf)]) -> Repair {
        self.repair_moved_scoped(tree, done, &[], None)
    }

    /// [`Vault::repair_moved`] for one note or drawing (`only`) or, with `None`, every one. `was` tells where notes were before they moved, as (now, was), for the notes
    /// whose own move is not in `done`: a link relative to the note's old folder is read from there. Drawings and canvases are repaired with the routines
    /// the rewrite of a rename uses for them (VAULT-016, EDIT-190).
    pub fn repair_moved_scoped(&mut self, tree: &TreeGuard, done: &[(PathBuf, PathBuf)], was: &[(PathBuf, PathBuf)], only: Option<&Path>) -> Repair {
        let by_old: HashMap<String, &PathBuf> = done.iter().map(|(f, t)| (name_key(&rel_to_string(f)), t)).filter(|(_, t)| self.abs(t).is_file()).collect();
        let old_for_new: HashMap<&Path, &Path> = done.iter().map(|(f, t)| (t.as_path(), f.as_path())).collect();
        let old_of: HashMap<&Path, &Path> = old_for_new.iter().map(|(t, f)| (*t, *f)).chain(was.iter().map(|(now, was)| (now.as_path(), was.as_path()))).collect();
        let mut out = Repair::default();
        let paths: Vec<PathBuf> = match only {
            Some(p) => vec![p.to_path_buf()],
            None => self.notes.keys().chain(self.drawings.keys()).cloned().collect(),
        };
        for rel in paths {
            let Some(n) = self.notes.get(&rel).map(|n| &**n).or_else(|| self.drawings.get(&rel)) else { continue };
            let old_dir = old_of.get(rel.as_path()).copied().unwrap_or(rel.as_path()).parent().unwrap_or(Path::new("")).to_path_buf();
            let text = n.text.clone();
            let mut edits: Vec<(std::ops::Range<usize>, String, PathBuf)> = Vec::new();
            let mut pairs: Vec<(PathBuf, PathBuf)> = Vec::new();
            for (l, r) in n.links.iter().zip(&n.resolved) {
                let lookup = |key: &str| by_old.get(key).copied();
                if let Some(want) = self.old_named(r, &l.target, &old_dir, &lookup) {
                    let written = self.link_text_for(&markdown::written_target(&text, l), want, &rel);
                    edits.push((l.target_range.clone(), markdown::replace_target(&text, l, &written), want.clone()));
                    if let Some(old) = old_for_new.get(want.as_path()) {
                        let pair = (old.to_path_buf(), want.clone());
                        if !pairs.contains(&pair) {
                            pairs.push(pair);
                        }
                    }
                }
            }
            if edits.is_empty() {
                continue;
            }
            let result = self.write_link_edits(tree, &rel, &text, edits);
            match result {
                Ok(true) => out.rewritten.push(rel),
                Ok(false) => {}
                Err(e) => out.failed.push(RepairFailure { note: rel, pairs, why: e.to_string() }),
            }
        }
        out
    }

    /// Write `edits` (place in `text`, new link text, file it points to) into the note, drawing or canvas `rel`, with the routines of
    /// the rewrite of a rename (VAULT-016, EDIT-190), only if the file still holds `text`. Whether it was changed.
    fn write_link_edits(&mut self, tree: &TreeGuard, rel: &Path, text: &str, edits: Vec<(std::ops::Range<usize>, String, PathBuf)>) -> io::Result<bool> {
        if self.notes.contains_key(rel) || !self.drawings.contains_key(rel) {
            return self.rewrite_note(tree, rel, text, edits.into_iter().map(|(r, new, _)| (r, new)).collect());
        }
        let ok = |r: &std::ops::Range<usize>| text.is_char_boundary(r.start) && text.is_char_boundary(r.end);
        let mut done = LinkUpdate::default();
        if crate::drawing::canvas::is_canvas_path(rel) {
            let triples: Vec<(String, String, PathBuf)> = edits.into_iter().filter(|(r, ..)| ok(r)).map(|(r, new, want)| (text[r].to_string(), new, want)).collect();
            self.rewrite_canvas(tree, rel, &triples, &mut done)?;
        } else {
            let pairs: Vec<(String, String)> = edits.into_iter().filter(|(r, ..)| ok(r)).map(|(r, new, _)| (text[r].to_string(), new)).collect();
            self.rewrite_drawing(tree, rel, &mut done, &|t: &str| replace_link_targets(t, &pairs))?;
        }
        Ok(!done.changed.is_empty())
    }

    /// Whether the link `target` (resolved to `resolved`) of a note whose folder was `old_dir` names a path that `lookup` knows by its key (`name_key`): the
    /// one test that the repair and [`Vault::names_old`] share. A link that resolves names the file it resolves to, and only that file; a red link names the path it
    /// spells, with or without the `.md` of a note, from the vault's top or relative to the note's old folder.
    fn old_named<V>(&self, resolved: &Option<PathBuf>, target: &str, old_dir: &Path, lookup: &dyn Fn(&str) -> Option<V>) -> Option<V> {
        let t = target.trim();
        match resolved {
            Some(r) => lookup(&name_key(&rel_to_string(r))).filter(|_| self.abs(r).is_file()),
            None if t.contains('/') && media_outside::spot(t).is_none() => {
                let cands = if is_relative_link(t) {
                    vec![normalize_path(old_dir, t)]
                } else {
                    let top = t.trim_start_matches('/');
                    let mut c = vec![normalize_path(Path::new(""), top)];
                    if !t.starts_with('/') {
                        c.push(normalize_path(old_dir, top));
                    }
                    c
                };
                // the index keeps the target of a link to a note without its `.md` (#1406); an exact file name wins, as in `resolve`
                cands.into_iter().flatten().find_map(|c| {
                    let key = name_key(&c);
                    lookup(&key).or_else(|| lookup(&format!("{key}.md")))
                })
            }
            None => None,
        }
    }

    /// Whether a link of the note or drawing `note` (whose path before it moved was `was`) still names `old`, read as the repair reads it (ADDON-042).
    pub fn names_old(&self, note: &Path, was: &Path, old: &Path) -> bool {
        let Some(n) = self.notes.get(note).map(|n| &**n).or_else(|| self.drawings.get(note)) else { return false };
        let key = name_key(&rel_to_string(old));
        let old_dir = was.parent().unwrap_or(Path::new(""));
        n.links.iter().zip(&n.resolved).any(|(l, r)| self.old_named(r, &l.target, old_dir, &|k: &str| (k == key).then_some(())).is_some())
    }

    /// Whether `rel` is a note or a drawing of the index (something whose links are rewritten).
    pub fn has_linker(&self, rel: &Path) -> bool {
        self.notes.contains_key(rel) || self.drawings.contains_key(rel)
    }

    /// Steps 1 to 3 of the rewrite of VAULT-016, after the files moved and the index was scanned: `plan` says what every
    /// link must point to now.
    fn rewrite_planned(&mut self, tree: &TreeGuard, plan: Vec<RewritePlan>, copied: Option<(&Path, &Path)>) -> LinkUpdate {
        // 1. work out every new text (nothing is written yet)
        enum Prepared {
            Note(PathBuf, String, String),
            /// a drawing: its link targets to change (old text, new text)
            Drawing(PathBuf, Vec<(String, String)>),
            /// a canvas (EDIT-190): its link targets to change (old text, new text, the file it points to now)
            Canvas(PathBuf, Vec<(String, String, PathBuf)>),
        }
        let mut prepared: Vec<Prepared> = Vec::new();
        for (src, text, links) in plan {
            if links.is_empty() {
                self.failed_rewrites.push((src, crate::i18n::tr("move-job-note-unread")));
                continue;
            }
            let is_drawing = self.drawings.contains_key(&src);
            // changed on disk in the meantime: leave it alone rather than edit the wrong place
            if self.notes.get(&src).map(|n| &**n).or_else(|| self.drawings.get(&src)).map(|n| n.text != text).unwrap_or(true) {
                self.failed_rewrites.push((src, "it was changed by another program meanwhile".into()));
                continue;
            }
            let edits = self.link_edits(&src, &text, links.iter().map(|(l, want)| (l, want.as_path())), copied);
            if edits.is_empty() || (!is_drawing && self.is_the_windows(&src, &text, &links)) {
                continue;
            }
            if is_drawing {
                let ok = |r: &std::ops::Range<usize>| text.is_char_boundary(r.start) && text.is_char_boundary(r.end);
                if crate::drawing::canvas::is_canvas_path(&src) {
                    let triples = edits.into_iter().filter(|(r, ..)| ok(r)).map(|(r, new, want)| (text[r].to_string(), new, want)).collect();
                    prepared.push(Prepared::Canvas(src, triples));
                } else {
                    let pairs = edits.into_iter().filter(|(r, ..)| ok(r)).map(|(r, new, _)| (text[r].to_string(), new)).collect();
                    prepared.push(Prepared::Drawing(src, pairs));
                }
                continue;
            }
            let new = apply_edits(&text, edits.into_iter().map(|(r, new, _)| (r, new)).collect());
            if new != text {
                prepared.push(Prepared::Note(src, text, new));
            }
        }
        // 2. check that every note is still what the plan was made from
        let mut ready = Vec::new();
        for p in prepared {
            match p {
                Prepared::Note(src, old, new) => match read_note_file(&self.abs(&src)).map(|(t, _)| t) {
                    Ok(d) if d == old => ready.push(Prepared::Note(src, old, new)),
                    Ok(_) => self.failed_rewrites.push((src, "it was changed by another program meanwhile".into())),
                    Err(e) => self.failed_rewrites.push((src, e.to_string())),
                },
                d => ready.push(d),
            }
        }
        // 3. write them; one failing does not stop the others, and the caller is told which
        let mut done = LinkUpdate::default();
        for p in ready {
            match p {
                Prepared::Note(src, old, new) => match self.write_rewrite(tree, &src, &old, &new) {
                    Ok(()) => done.changed.push(src),
                    Err(e) => self.failed_rewrites.push((src, e.to_string())),
                },
                Prepared::Drawing(src, pairs) => match self.rewrite_drawing(tree, &src, &mut done, &|t: &str| replace_link_targets(t, &pairs)) {
                    Ok(()) => {}
                    Err(e) => self.failed_rewrites.push((src, e.to_string())),
                },
                Prepared::Canvas(src, triples) => match self.rewrite_canvas(tree, &src, &triples, &mut done) {
                    Ok(()) => {}
                    Err(e) => self.failed_rewrites.push((src, e.to_string())),
                },
            }
        }
        done
    }

    /// The new text of each link of `text`, a note or drawing at `src`, that does not reach the file named beside it: (range, new text, that
    /// file). With `copied` (a file and its copy) a link to the copy keeps the old file's name as its text.
    fn link_edits<'a>(&self, src: &Path, text: &str, links: impl Iterator<Item = (&'a LinkSpan, &'a Path)>, copied: Option<(&Path, &Path)>) -> Vec<(std::ops::Range<usize>, String, PathBuf)> {
        links
            .filter(|(l, want)| self.resolve(&l.target, Some(src)).as_deref() != Some(*want))
            .map(|(l, want)| {
                let written = self.link_text_for(&markdown::written_target(text, l), want, src);
                let (range, new) = match copied.and_then(|(from, to)| from.file_name().filter(|_| want == to)) {
                    Some(name) => markdown::replace_target_showing(text, l, &written, &name.to_string_lossy()),
                    None => (l.target_range.clone(), markdown::replace_target(text, l, &written)),
                };
                (range, new, want.to_path_buf())
            })
            .collect()
    }

    /// Whether the window holds the note `src`, so that a move job does not write it (VAULT-072): what its links have to reach is told then.
    fn is_the_windows(&self, src: &Path, text: &str, links: &[(LinkSpan, PathBuf)]) -> bool {
        let wanted = || links.iter().map(|(l, want)| (markdown::written_target(text, l), want.clone())).collect();
        self.claims.as_ref().is_some_and(|c| !c.job_takes(src, wanted))
    }

    /// Rewrite the links of the canvas at `rel` (EDIT-190): the `file` of file nodes that is one of
    /// the old `triples` becomes the full path of the file it points to now, and the links in text
    /// nodes and in group and edge labels change as in notes. Only those JSON strings are replaced; the rest of the file stays
    /// byte for byte.
    fn rewrite_canvas(&mut self, tree: &TreeGuard, rel: &Path, triples: &[(String, String, PathBuf)], done: &mut LinkUpdate) -> io::Result<()> {
        let pairs: Vec<(String, String)> = triples.iter().map(|(old, new, _)| (old.clone(), new.clone())).collect();
        let file_edit = |f: &str| triples.iter().find(|(old, ..)| old == f).map(|(.., want)| rel_to_string(want));
        let text_edit = |t: &str| replace_link_targets(t, &pairs);
        self.rewrite_checked(tree, rel, done, &|original: &str| crate::drawing::canvas_rewrite::rewrite_links(original, &file_edit, &text_edit).map_err(io::Error::other))
    }

    /// Rewrite the link texts of the drawing at `rel` with `edit` (a canvas goes through
    /// [`Vault::rewrite_canvas`]).
    fn rewrite_drawing(&mut self, tree: &TreeGuard, rel: &Path, done: &mut LinkUpdate, edit: &dyn Fn(&str) -> String) -> io::Result<()> {
        self.rewrite_checked(tree, rel, done, &|original: &str| crate::drawing::rewrite_link_texts(rel, original, edit).map_err(io::Error::other))
    }

    /// The write of [`Vault::rewrite_canvas`] and [`Vault::rewrite_drawing`] (#1432): the file is read, `make` gives its new text (None: nothing to change), and the file is
    /// replaced only if it still holds the bytes that were read ([`replace_file_bytes`]). When another program saved it in between, its version stays, the file is read
    /// again and `make` is applied to the new text, at most [`NOTE_TRIES`] times in all; then the answer is an error (the caller lists the file in `failed_rewrites`, as
    /// for a note). A file deleted meanwhile is an error as well and is not made again.
    fn rewrite_checked(&mut self, tree: &TreeGuard, rel: &Path, done: &mut LinkUpdate, make: &dyn Fn(&str) -> io::Result<Option<String>>) -> io::Result<()> {
        let abs = self.abs_checked(rel)?;
        for _ in 0..NOTE_TRIES {
            let bytes = fsutil::read(&abs)?;
            let original = String::from_utf8(bytes.clone()).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, format!("{}: not valid UTF-8 text", abs.display())))?;
            let Some(text) = make(&original)? else { return Ok(()) };
            if replace_file_bytes(tree, &self.root, rel, &bytes, text.as_bytes())? == BytesWrite::Written {
                done.changed.push(rel.to_path_buf());
                if self.index_drawing(rel) {
                    self.reparse_drawing(rel);
                    self.generation += 1;
                }
                return Ok(());
            }
        }
        Err(io::Error::other("it was changed by another program meanwhile"))
    }

    /// How a link that was written as `written` in the note `src` should be written so it
    /// resolves to `want`: the shortest such form. A name stays a name (unless another file of
    /// that name would win), a path keeps its folder part, a `./`/`../` path stays relative,
    /// and a `.md` is kept or left out as before.
    pub fn link_text_for(&self, written: &str, want: &Path, src: &Path) -> String {
        let had_md = written.len() > 3 && written.is_char_boundary(written.len() - 3) && written[written.len() - 3..].eq_ignore_ascii_case(".md");
        let shape = |s: String| if had_md { s } else { markdown::strip_md_ext(&s).to_string() };
        let ok = |s: &str| self.resolve(s, Some(src)).as_deref() == Some(want);
        let full = shape(rel_to_string(want));
        if is_relative_link(written.trim()) {
            let rel = shape(relative_link(src.parent().unwrap_or(Path::new("")), want));
            if ok(&rel) {
                return rel;
            }
        } else if !written.contains('/') || !full.contains('/') {
            // by name: the file name alone, if that finds the right file from here
            let name = shape(want.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            if ok(&name) {
                return name;
            }
        }
        if full.contains('/') {
            full
        } else {
            // a note at the top of the vault, whose name finds another file: `/Plan`
            format!("/{full}")
        }
    }

    /// Write `new` over the note `rel` if it still holds `old` on disk, and update the index. Checked twice: the text is compared, and the replace
    /// itself ([`replace_note_file`]) happens only if the file still holds the bytes that were compared, so a program that saved in between is not
    /// overwritten (DATA-003, #1430). No second try: the plan's offsets belong to `old`.
    fn write_rewrite(&mut self, tree: &TreeGuard, rel: &Path, old: &str, new: &str) -> io::Result<()> {
        self.refuse_diagram(rel)?;
        let abs = self.abs(rel);
        let read = read_note_bytes(&abs)?;
        if read.text != old {
            return Err(io::Error::other("it was changed by another program meanwhile"));
        }
        self.refuse_failed_read(rel, &read.text)?;
        // a rewrite by the host is no edit of a part that an add-on, an import or the chat archive keeps a check value for (OWN-013)
        let new = &crate::note_rules::rewritten(old, new);
        match replace_note_file(tree, &self.root, rel, &read.bytes, new, read.form)? {
            NoteWrite::Written => {
                self.index_written(rel, new);
                self.set_note_form(rel, read.form);
                Ok(())
            }
            NoteWrite::Changed => Err(io::Error::other("it was changed by another program meanwhile")),
        }
    }

    /// Apply `edits` (range in `text` -> new text) to the note `rel`, whose text is `text`, write
    /// it in one step and update the index. Returns whether anything changed.
    fn rewrite_note(&mut self, tree: &TreeGuard, rel: &Path, text: &str, edits: Vec<(std::ops::Range<usize>, String)>) -> io::Result<bool> {
        let out = apply_edits(text, edits);
        if out == text {
            return Ok(false);
        }
        self.write_rewrite(tree, rel, text, &out)?;
        Ok(true)
    }

    /// The text of the note `note` as the index has it and the same text with every link that
    /// resolves to `from` pointing at `to` instead (VAULT-064): only the link's target changes, the
    /// display text, alias, size and heading stay. `to` must be in the index (a rescan after it was
    /// written). None when no link of the note resolves to `from`.
    pub fn retargeted_note_text(&self, note: &Path, from: &Path, to: &Path) -> Option<(String, String)> {
        let n = self.notes.get(note)?;
        let text = n.text.clone();
        let edits: Vec<_> = n
            .links
            .iter()
            .zip(&n.resolved)
            .filter(|(_, r)| r.as_deref() == Some(from))
            .map(|(l, _)| {
                let written = self.link_text_for(&markdown::written_target(&text, l), to, note);
                (l.target_range.clone(), markdown::replace_target(&text, l, &written))
            })
            .collect();
        if edits.is_empty() {
            return None;
        }
        let new = apply_edits(&text, edits);
        // what the buffer takes over is what the vault writes for the same rewrite (OWN-013)
        (new != text).then(|| {
            let new = crate::note_rules::rewritten(&text, &new);
            (text, new)
        })
    }

    /// Fix the red path links of the note `rel` whose file name exists exactly once in the vault
    /// (LINK-012): each is rewritten to point at that file. Returns how many were fixed.
    pub fn auto_fix_links(&mut self, tree: &TreeGuard, rel: &Path) -> io::Result<usize> {
        tree.covers(&self.root)?;
        let Some(n) = self.notes.get(rel) else { return Ok(0) };
        let text = n.text.clone();
        let mut edits = Vec::new();
        for (l, r) in n.links.iter().zip(&n.resolved) {
            if r.is_some() {
                continue;
            }
            if let [only] = self.fix_candidates(&l.target, Some(rel)).as_slice() {
                let written = self.link_text_for(&markdown::written_target(&text, l), only, rel);
                edits.push((l.target_range.clone(), markdown::replace_target(&text, l, &written)));
            }
        }
        let count = edits.len();
        Ok(if self.rewrite_note(tree, rel, &text, edits)? { count } else { 0 })
    }

    /// Point every red link with the target `target` in the note `rel` at the file `to` (the
    /// "Fix link" action of LINK-012). Returns how many links changed.
    pub fn fix_link(&mut self, tree: &TreeGuard, rel: &Path, target: &str, to: &Path) -> io::Result<usize> {
        tree.covers(&self.root)?;
        let Some(n) = self.notes.get(rel) else { return Ok(0) };
        let text = n.text.clone();
        let edits: Vec<_> = n
            .links
            .iter()
            .zip(&n.resolved)
            .filter(|(l, r)| r.is_none() && l.target == target)
            .map(|(l, _)| {
                let written = self.link_text_for(&markdown::written_target(&text, l), to, rel);
                (l.target_range.clone(), markdown::replace_target(&text, l, &written))
            })
            .collect();
        let count = edits.len();
        Ok(if self.rewrite_note(tree, rel, &text, edits)? { count } else { 0 })
    }

    /// Move a file or folder to `<vault>/.trash/<date>/<its path in the vault>` instead of
    /// deleting it for good (VAULT-017). Nothing there is replaced: a taken path gets ` (2)`,
    /// ` (3)` … before the extension. Returns where it went, relative to the vault.
    pub fn trash(&mut self, tree: &TreeGuard, rel: &Path) -> io::Result<PathBuf> {
        let dest = move_to_trash(tree, &self.root, rel)?;
        self.rescan();
        Ok(dest)
    }

    /// Put an entry of the dated trash (`.trash/<date>/<path>`) back at its original path
    /// (VAULT-020, VAULT-057). Never replaces: if something is there, it stays and nothing moves.
    /// The folders it leaves empty in the trash are removed.
    /// Returns the restored path, relative to the vault.
    #[cfg(test)]
    pub fn restore(&mut self, tree: &TreeGuard, trash_rel: &Path) -> io::Result<PathBuf> {
        let orig = trash_origin(trash_rel).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "that is not an entry of the dated trash"))?;
        self.restore_to(tree, trash_rel, &orig)
    }

    /// [`Vault::restore`] to the path `orig` that the Trash view names: for a folder that was moved to the trash whole,
    /// or something in it, that is not the path it has in the trash (` (2)` of a name that was taken, VAULT-059).
    pub fn restore_to(&mut self, tree: &TreeGuard, trash_rel: &Path, orig: &Path) -> io::Result<PathBuf> {
        tree.covers(&self.root)?;
        trash_origin(trash_rel).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "that is not an entry of the dated trash"))?;
        let orig = orig.to_path_buf();
        // git's and Shale's own folders are never a place to restore to: a restored hook or setting would be run (SEC-047)
        if let Some(part) = reserved_part(&orig) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("“{}” cannot be restored into “{part}”: that folder is git's or Shale's own", rel_to_string(&orig))));
        }
        self.abs_checked(trash_rel)?;
        let to = self.abs_checked(&orig)?;
        crate::git::drives::refuse_move(&self.root, &to)?;
        if fs::symlink_metadata(self.abs(trash_rel)).is_err() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "it is no longer in the trash"));
        }
        if let Some(parent) = to.parent() {
            fsutil::make_dirs_in(&self.root, parent)?;
        }
        match fsutil::rename_noreplace(&self.abs(trash_rel), &to) {
            Ok(()) => {
                // the folders the item was in, in the trash, are empty now (the day itself too, when it was the last): they go
                let day_dir = self.abs(trash_rel.components().take(2).collect::<PathBuf>().as_path());
                let mut dir = self.abs(trash_rel);
                while dir.pop() && dir.starts_with(&day_dir) && fs::remove_dir(&dir).is_ok() {}
                // the day's note of folders kept whole forgets what is gone, and the day goes when only that was left (VAULT-059)
                crate::trash::tidy_day(tree, &self.root, &trash_rel.components().take(2).collect::<PathBuf>());
                self.rescan();
                Ok(orig)
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("“{}” is already there; the trashed copy stays in the trash", rel_to_string(&orig)))),
            Err(e) => Err(e),
        }
    }

    /// Nodes and edges for the graph view. Unresolved link targets become extra nodes.
    pub fn graph(&self, include_missing: bool) -> (Vec<GraphNode>, Vec<(usize, usize)>) {
        let mut nodes: Vec<GraphNode> = Vec::new();
        let mut idx: HashMap<String, usize> = HashMap::new();
        for f in &self.files {
            if !f.kind.is_note_or_drawing() || self.is_shadow_copy(&f.rel) {
                continue;
            }
            idx.insert(rel_to_string(&f.rel), nodes.len());
            nodes.push(self.file_node(f));
        }
        self.add_diagram_nodes(&mut nodes, &mut idx, &|_| true);
        let mut edges = HashSet::new();
        // in the order of the paths: the missing notes get the same places in the graph every start
        let mut linkers: Vec<_> = self.visible_readers().collect();
        linkers.sort_by(|a, b| a.0.cmp(b.0));
        for (src, n) in linkers {
            let Some(&a) = idx.get(&rel_to_string(src)) else { continue };
            for (l, r) in n.links.iter().zip(n.resolved.iter()) {
                let b = match r {
                    Some(p) => match idx.get(&rel_to_string(p)) {
                        Some(&b) => b,
                        None => continue,
                    },
                    None => {
                        // an outside link is no missing note (MEDIA-016)
                        if !include_missing || l.target.is_empty() || l.is_outside() {
                            continue;
                        }
                        let key = format!("missing:{}", name_key(&l.target));
                        *idx.entry(key.clone()).or_insert_with(|| {
                            nodes.push(GraphNode { key, label: l.target.clone(), rel: None, kind: FileKind::Other, day: None, modified_day: None, ty: String::new() });
                            nodes.len() - 1
                        })
                    }
                };
                if a != b {
                    edges.insert((a.min(b), a.max(b)));
                }
            }
        }
        let mut e: Vec<_> = edges.into_iter().collect();
        e.sort();
        (nodes, e)
    }

    /// The `type:` values the notes of the vault have, each with how many notes (LINK-067): the counts the vault keeps per file
    /// ([`Vault::refresh_type`]) with the limits of `note_types::limit_counts`, so it reads no note and makes no pass over them. Asked for when
    /// [`Vault::types_epoch`] moved, never per frame.
    pub fn type_values(&self) -> Vec<(String, usize)> {
        crate::note_types::limit_counts(&self.type_counts)
    }

    /// A number that moves only when the set or the counts of the `type:` values changed (a note got, lost or changed its value, or went), not when
    /// other text changed: what is made from the values is made again only when it moves (LINK-067).
    pub fn types_epoch(&self) -> u64 {
        self.types_epoch
    }

    /// Read the `type:` of the note `rel` again from the text the index holds and keep it (LINK-067): the one note's old value is taken off the
    /// counts and its new one put on.
    fn refresh_type(&mut self, rel: &Path) {
        #[cfg(test)]
        TYPE_READS.with(|c| c.set(c.get() + 1));
        let read = self.notes.get(rel).map(|n| guarded(&n.text, || crate::note_types::type_value(&n.text)));
        let now = match read {
            Some(Ok(v)) => v.filter(|v| v.chars().count() <= crate::note_types::MAX_VALUE_CHARS),
            // the reading failed: the note is an unreadable one and has no type (DATA-034)
            Some(Err(_)) => {
                self.mark_read_failed(rel);
                None
            }
            None => None,
        };
        self.set_type(rel, now);
    }

    /// Keep `now` as the value of the note `rel`; the epoch moves when that is not what was kept.
    fn set_type(&mut self, rel: &Path, now: Option<String>) {
        if self.type_of.get(rel) == now.as_ref() {
            return;
        }
        if let Some(old) = self.type_of.remove(rel) {
            if let Some(n) = self.type_counts.get_mut(&old) {
                *n -= 1;
                if *n == 0 {
                    self.type_counts.remove(&old);
                }
            }
        }
        if let Some(v) = now {
            *self.type_counts.entry(v.clone()).or_default() += 1;
            self.type_of.insert(rel.to_path_buf(), v);
        }
        self.types_epoch += 1;
    }

    /// The kept `type:` value of the note `rel` ([`Vault::refresh_type`]); nothing is read.
    pub fn kept_type(&self, rel: &Path) -> Option<&str> {
        self.type_of.get(rel).map(String::as_str)
    }

    /// The `type:` of the front matter of the note `rel` (`note_types::type_value`); none for a file that is no note or has none (LINK-048).
    pub fn type_value_of(&self, rel: &Path) -> Option<String> {
        #[cfg(test)]
        if self.notes.contains_key(rel) {
            GRAPH_TEXT_READS.with(|c| c.set(c.get() + 1));
        }
        self.notes.get(rel).and_then(|n| crate::note_types::type_value(&n.text))
    }
}

/// Where a link shows a file (`Vault::resolve_media`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    /// A file of the vault, by its path in it.
    Vault(PathBuf),
    /// A library link or a file link: found, missing, or a library not set up here.
    Outside(Outside),
    /// An outside file whose first look is still on its way (MEDIA-024, only from `look_media`): a
    /// frame shows a quiet loading state.
    Checking { abs: PathBuf, kind: crate::media::Kind },
    /// Neither: a note that does not exist, or a link of no media kind.
    Nothing,
}

impl Shown {
    /// The file to show as `(path for the kind of file, absolute path)`: for a file of the vault its
    /// path in it and where it is; for an outside file its absolute path twice. None for the rest.
    pub fn file(&self, vault: &Vault) -> Option<(PathBuf, PathBuf)> {
        match self {
            Shown::Vault(rel) => Some((rel.clone(), vault.abs(rel))),
            Shown::Outside(Outside::Found { abs, .. }) => Some((abs.clone(), abs.clone())),
            _ => None,
        }
    }

    /// The outside file whose first look is still on its way: a frame shows a quiet loading state (MEDIA-024).
    pub fn checking(&self) -> Option<&Path> {
        match self {
            Shown::Checking { abs, .. } => Some(abs),
            _ => None,
        }
    }

    /// What to say in place of a media file that is outside and cannot be shown.
    pub fn notice(&self) -> Option<String> {
        match self {
            Shown::Outside(o) => o.notice(),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphNode {
    pub key: String,
    pub label: String,
    pub rel: Option<PathBuf>,
    pub kind: FileKind,
    /// the calendar day the note was made (`note_props::created_day`, the day number); none for a missing note and one without a date (LINK-031)
    pub day: Option<i64>,
    /// the calendar day the note's body was last changed (`note_props::modified_day`); the graph's build puts it in `day` when the rings go by the modified date
    /// and then clears it, so it is never part of a built graph (LINK-056)
    pub modified_day: Option<i64>,
    /// the id of the note's type in the registry (LINK-048): empty from [`Vault::graph`], filled in by the graph's build, which has the registry
    pub ty: String,
}

/// Walk `rel` below `root`. A symbolic link (on Windows also a junction) is listed in `links` and
/// never followed, a file or a folder behind it is not looked at (VAULT-007, VAULT-008).
fn walk(root: &Path, rel: &Path, files: &mut Vec<FileEntry>, folders: &mut Vec<PathBuf>, links: &mut Vec<LinkEntry>) {
    let Ok(rd) = fs::read_dir(root.join(rel)) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let r = rel.join(&name);
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            folders.push(r.clone());
            walk(root, &r, files, folders, links);
        } else if ft.is_symlink() {
            let target = fs::read_link(root.join(&r)).ok();
            links.push(LinkEntry { rel: r, target });
        } else if ft.is_file() {
            let kind = kind_of(&r);
            let meta = e.metadata().ok();
            let modified = meta.as_ref().and_then(|m| m.modified().ok());
            let created = meta.as_ref().and_then(|m| m.created().ok()).or(modified);
            files.push(FileEntry { link_name: link_name_of(&r, kind), rel: r, kind, created, modified });
        }
    }
}

#[cfg(test)]
pub(crate) mod race_tests;

#[cfg(test)]
mod bom_tests;

#[cfg(test)]
mod unreadable_tests;

#[cfg(test)]
mod own_write_tests;
#[cfg(test)]
mod second_look_tests;

#[cfg(test)]
mod tests {
    use super::*;

    // spec: NET-013 (the scan's copy of the known stamps finds each path, and only those)
    #[test]
    fn known_stamps_lookup_finds_each_path() {
        let stamp = |len| {
            Some(FileStamp {
                modified: None,
                len,
                #[cfg(unix)]
                ino: 1,
                #[cfg(unix)]
                ctime: (0, 0),
                #[cfg(windows)]
                id: None,
            })
        };
        let items = [("b/Zed.md", stamp(3)), ("a.md", stamp(1)), ("b/a.md", None), ("ä.md", stamp(4)), ("b", stamp(2))];
        let known = KnownStamps::new(items.iter().map(|(p, s)| (Path::new(p), *s)));
        for (p, s) in &items {
            assert_eq!(known.get(Path::new(p)), *s, "{p}");
        }
        assert_eq!(known.get(Path::new("b/Zed")), None);
        assert_eq!(known.get(Path::new("missing.md")), None);
        assert_eq!(KnownStamps::default().get(Path::new("a.md")), None);
    }

    fn temp_vault(tag: &str) -> test_dir::TestDir {
        test_dir::TestDir::new(&format!("test-{tag}"))
    }

    /// The user guide plus `Plain.excalidraw` (label "see [[Notes and links]]", a `link` field to the
    /// abstract of the thesis sample by path), `Plugin.excalidraw.md` (the same, in the plugin's
    /// format) and `Overview.canvas` (file cards of both notes).
    fn vault_with_drawings(tag: &str) -> (test_dir::TestDir, Vault) {
        let d = temp_vault(tag);
        crate::userguide::write_demo_vault(&d).unwrap();
        let mut scene = crate::drawing::Scene::parse(&crate::drawing::SAMPLE_SCENE.replace("\"Idea\"", "\"see [[Notes and links]]\"")).unwrap();
        scene.elements[3].extra.insert("link".into(), serde_json::json!("[[Thesis sample/Abstract]]"));
        let canvas = r#"{"nodes":[{"id":"a","type":"file","file":"Notes and links.md","x":0,"y":0,"width":240,"height":70},{"id":"b","type":"file","file":"Thesis sample/Abstract.md","x":0,"y":160,"width":240,"height":70}],"edges":[]}"#;
        fs::write(d.join("Overview.canvas"), canvas).unwrap();
        fs::write(d.join("Plain.excalidraw"), scene.to_json()).unwrap();
        fs::write(d.join("Plugin.excalidraw.md"), crate::drawing::excalidraw_md::new_file(&scene)).unwrap();
        let v = Vault::open(&d).unwrap();
        (d, v)
    }

    fn texts(v: &Vault, rel: &str) -> Vec<String> {
        crate::drawing::Scene::read_file(&v.abs(Path::new(rel))).unwrap().live().filter_map(|e| e.text.clone()).collect()
    }

    // spec: DRAW-007
    #[test]
    fn both_link_forms_of_the_plugin_resolve_to_its_drawing_also_as_embeds() {
        let (_d, v) = vault_with_drawings("plugin-link-forms");
        let text = "[[Plugin.excalidraw]] [[Plugin.excalidraw.md]] ![[Plugin.excalidraw]] ![[Plugin.excalidraw.md|300]]";
        let links = crate::markdown::find_links(text);
        assert_eq!(links.iter().map(|l| l.embed).collect::<Vec<_>>(), [false, false, true, true]);
        for l in &links {
            assert_eq!(v.resolve(&l.target, Some(Path::new("Notes and links.md"))), Some(PathBuf::from("Plugin.excalidraw.md")), "{}", l.target);
        }
        assert_eq!(v.resolve("Plain.excalidraw", None), Some(PathBuf::from("Plain.excalidraw")), "a plain drawing by its name");
    }

    // spec: DRAW-016
    #[test]
    fn drawings_and_canvases_link_like_notes() {
        let (d, v) = vault_with_drawings("drawing-links");
        let bl = v.backlinks(Path::new("Notes and links.md"));
        let from = |rel: &str| bl.iter().find(|(p, _)| p == Path::new(rel)).map(|(_, lines)| lines.iter().map(|l| l.1.clone()).collect::<Vec<_>>());
        assert_eq!(from("Plain.excalidraw"), Some(vec!["see [[Notes and links]]".to_string()]), "the label's text is the line");
        assert_eq!(from("Plugin.excalidraw.md"), Some(vec!["see [[Notes and links]]".to_string()]));
        assert_eq!(from("Overview.canvas"), Some(vec!["[[Notes and links.md]]".to_string()]), "canvas file cards count");
        // the link field counts too, and the drawing has outgoing links
        assert!(v.backlinks(Path::new("Thesis sample/Abstract.md")).iter().any(|(p, _)| p == Path::new("Plain.excalidraw")));
        let out: Vec<String> = v.outgoing(Path::new("Plain.excalidraw")).into_iter().map(|o| o.1).collect();
        assert_eq!(out, vec!["Notes and links".to_string(), "Thesis sample/Abstract".into()]);
        // graph edges from drawings and canvases
        let (nodes, edges) = v.graph(false);
        let at = |rel: &str| nodes.iter().position(|n| n.rel.as_deref() == Some(Path::new(rel))).unwrap();
        let edge = |a: &str, b: &str| edges.contains(&(at(a).min(at(b)), at(a).max(at(b))));
        assert!(edge("Plain.excalidraw", "Notes and links.md") && edge("Overview.canvas", "Notes and links.md") && edge("Plugin.excalidraw.md", "Thesis sample/Abstract.md"));
        // a drawing changed on disk is read again
        let mut v = v;
        let changed = fs::read_to_string(d.join("Plain.excalidraw")).unwrap().replace("see [[Notes and links]]", "see [[Tasks]]");
        fs::write(d.join("Plain.excalidraw"), changed).unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        fs::File::options().write(true).open(d.join("Plain.excalidraw")).unwrap().set_modified(later).unwrap();
        v.rescan();
        assert!(v.backlinks(Path::new("Tasks.md")).iter().any(|(p, _)| p == Path::new("Plain.excalidraw")));
        assert!(!v.backlinks(Path::new("Notes and links.md")).iter().any(|(p, _)| p == Path::new("Plain.excalidraw")));
    }

    // spec: DRAW-017
    #[test]
    fn renaming_and_moving_update_drawings_and_canvases() {
        let (d, mut v) = vault_with_drawings("drawing-rename");
        let canvas_before = fs::read_to_string(d.join("Overview.canvas")).unwrap();
        let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Notes and links.md"), Path::new("Thoughts.md"), true).unwrap();
        for rel in ["Plain.excalidraw", "Plugin.excalidraw.md"] {
            assert!(done.changed.contains(&PathBuf::from(rel)), "{rel}: {done:?}");
            assert!(texts(&v, rel).contains(&"see [[Thoughts]]".to_string()), "{rel}: {:?}", texts(&v, rel));
        }
        // the plugin file keeps its layout, and its text list has the new link
        let plugin = fs::read_to_string(d.join("Plugin.excalidraw.md")).unwrap();
        assert!(plugin.starts_with("---\n\nexcalidraw-plugin: parsed") && plugin.contains("```compressed-json") && plugin.contains("see [[Thoughts]] ^"));
        // the canvas's file card follows, and nothing else in the file changes (EDIT-190)
        assert!(done.changed.contains(&PathBuf::from("Overview.canvas")), "{done:?}");
        assert_eq!(fs::read_to_string(d.join("Overview.canvas")).unwrap(), canvas_before.replace("\"file\":\"Notes and links.md\"", "\"file\":\"Thoughts.md\""));
        assert!(v.backlinks(Path::new("Thoughts.md")).iter().any(|(p, _)| p == Path::new("Plain.excalidraw")));
        // moving the garden plan: path links in drawings follow, and the canvas's file card
        fs::create_dir_all(d.join("Archive")).unwrap();
        v.rescan();
        let (_, done) = v.move_into(crate::git::TreeGuard::shared_test(), Path::new("Thesis sample/Abstract.md"), Path::new("Archive")).unwrap();
        assert!(done.changed.contains(&PathBuf::from("Plain.excalidraw")), "{done:?}");
        let link = |rel: &str| crate::drawing::Scene::read_file(&v.abs(Path::new(rel))).unwrap().elements[3].extra["link"].clone();
        assert_eq!(link("Plain.excalidraw"), serde_json::json!("[[Archive/Abstract]]"));
        assert_eq!(link("Plugin.excalidraw.md"), serde_json::json!("[[Archive/Abstract]]"));
        assert!(done.changed.contains(&PathBuf::from("Overview.canvas")), "{done:?}");
        assert!(fs::read_to_string(d.join("Overview.canvas")).unwrap().contains("\"file\":\"Archive/Abstract.md\""));
    }

    // spec: LINK-002, LINK-003, LINK-007, VAULT-002
    #[test]
    fn resolve_and_backlinks() {
        let d = temp_vault("resolve");
        crate::userguide::write_demo_vault(&d).unwrap();
        let v = Vault::open(&d).unwrap();
        assert!(v.exists("Notes and links", None));
        assert!(v.exists("notes and links", None));
        assert!(v.exists("Abstract", None));
        assert!(v.exists("Thesis sample/Abstract", None));
        assert!(v.exists("How notes connect.excalidraw", None));
        assert!(!v.exists("Reading list", None));
        let bl = v.backlinks(Path::new("Notes and links.md"));
        let srcs: Vec<_> = bl.iter().map(|b| rel_to_string(&b.0)).collect();
        assert!(srcs.contains(&"Start here.md".to_string()));
        assert!(srcs.contains(&"Editor.md".to_string()));
        assert!(srcs.contains(&"Glossary.md".to_string()));
    }

    // spec: LINK-007
    #[test]
    fn link_007_mentions_are_plain_text_names_and_outgoing_links_are_existing_or_missing() {
        let d = temp_vault("link007");
        fs::write(d.join("Target note.md"), "# Target note\n\nSee [[Linked only]] and [[Not there]].\n").unwrap();
        fs::write(d.join("Linked only.md"), "# Linked only\n\nBack to [[Target note]] by link.\n").unwrap();
        fs::write(d.join("Mentions.md"), "# Mentions\n\nThe target note is discussed here.\nAnother line.\n").unwrap();
        fs::write(d.join("Both.md"), "# Both\n\n[[Target note]] is linked, nothing else.\n").unwrap();
        let v = Vault::open(&d).unwrap();
        let target = Path::new("Target note.md");
        // a plain-text mention counts (any case, with its line), a link does not, the note itself does not
        let mentions = v.unlinked_mentions(target);
        let srcs: Vec<_> = mentions.iter().map(|m| rel_to_string(&m.0)).collect();
        assert_eq!(srcs, vec!["Mentions.md".to_string()], "{mentions:?}");
        assert_eq!(mentions[0].1, vec![(2, "The target note is discussed here.".to_string())]);
        // outgoing: each link with its target, resolved when the note exists and not when it is missing
        let out = v.outgoing(target);
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(out[0].1, "Linked only");
        assert_eq!(out[0].2, Some(PathBuf::from("Linked only.md")));
        assert_eq!(out[1].1, "Not there");
        assert_eq!(out[1].2, None);
    }

    // spec: TASK-003
    #[test]
    fn tasks_across_vault() {
        let d = temp_vault("tasks");
        crate::userguide::write_demo_vault(&d).unwrap();
        let v = Vault::open(&d).unwrap();
        let tasks = v.all_tasks();
        assert!(tasks.len() >= 6);
        assert!(tasks.iter().any(|(_, t)| t.done));
        assert!(tasks.iter().any(|(_, t)| t.due.is_some()));
    }

    // spec: VAULT-011, VAULT-013, VAULT-017
    #[test]
    fn create_from_missing_link_and_rename() {
        let d = temp_vault("rename");
        crate::userguide::write_demo_vault(&d).unwrap();
        let mut v = Vault::open(&d).unwrap();
        let p = typed_path(&v, Path::new(""), "Reading list");
        assert_eq!(p, PathBuf::from("Reading list.md"));
        v.create_file(crate::git::TreeGuard::shared_test(), &p, "# Reading list\n").unwrap();
        assert!(v.exists("Reading list", None));
        // rename Notes and links -> Thoughts updates links elsewhere
        let changed = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Notes and links.md"), Path::new("Thoughts.md"), true).unwrap();
        assert!(!changed.changed.is_empty());
        let start = &v.notes[Path::new("Start here.md")].text;
        assert!(start.contains("[[Thoughts]]"));
        assert!(!start.contains("[[Notes and links]]"));
        assert!(!v.exists("Notes and links", None));
        // duplicate name gets a number
        let p2 = typed_path(&v, Path::new(""), "Thoughts");
        assert_eq!(p2, PathBuf::from("Thoughts 1.md"));
        // trash
        let gone = v.trash(crate::git::TreeGuard::shared_test(), Path::new("Reading list.md")).unwrap();
        assert!(!v.exists("Reading list", None));
        assert!(d.join(&gone).exists());
        assert_eq!(gone, Path::new(".trash").join(crate::today::today_string()).join("Reading list.md"));
    }

    // spec: VAULT-002, VAULT-061
    #[test]
    fn vault_002_drawings_notes_and_attachments_are_told_apart_by_the_name() {
        for (name, kind) in [
            ("A.excalidraw", FileKind::Drawing),
            ("A.excalidraw.md", FileKind::Drawing),
            ("Map.canvas", FileKind::Drawing),
            ("Sub/Plan.Excalidraw.MD", FileKind::Drawing),
            ("A.md", FileKind::Note),
            ("A.MD", FileKind::Note),
            ("excalidraw.md", FileKind::Note),
            ("notes.canvas.md", FileKind::Note),
            ("pic.png", FileKind::Other),
            ("A.txt", FileKind::Text),
            ("README", FileKind::Other),
        ] {
            assert_eq!(kind_of(Path::new(name)), kind, "{name}");
        }
        // and the vault lists every file with that kind
        let (v, _d) = vault_with("kinds", &[("a.md", "x"), ("b.excalidraw", "{}"), ("c.excalidraw.md", "x"), ("d.canvas", "{}"), ("e.pdf", "x")]);
        let kinds: Vec<(String, FileKind)> = v.files.iter().map(|f| (rel_to_string(&f.rel), f.kind)).collect();
        assert_eq!(kinds, vec![("a.md".into(), FileKind::Note), ("b.excalidraw".into(), FileKind::Drawing), ("c.excalidraw.md".into(), FileKind::Drawing), ("d.canvas".into(), FileKind::Drawing), ("e.pdf".into(), FileKind::Other)]);
    }

    // spec: QUERY-044
    #[test]
    fn query_044_a_base_file_has_its_own_kind_its_text_is_kept_and_it_is_no_note() {
        for (name, kind) in [("Tasks.base", FileKind::Base), ("Sub/Plan.BASE", FileKind::Base), ("notes.base.md", FileKind::Note), (".base", FileKind::Other), ("base", FileKind::Other)] {
            assert_eq!(kind_of(Path::new(name)), kind, "{name}");
        }
        let (mut v, d) = vault_with("base-kind", &[("a.md", "[[Tasks.base]]"), ("Tasks.base", "views: []\n")]);
        assert_eq!(v.file(Path::new("Tasks.base")).map(|f| f.kind), Some(FileKind::Base));
        assert_eq!(v.bases[Path::new("Tasks.base")].text.as_ref(), "views: []\n");
        assert!(!v.notes.contains_key(Path::new("Tasks.base")), "a base is no note: it has no links and no tasks");
        assert_eq!(v.file(Path::new("Tasks.base")).map(|f| f.display_name()), Some("Tasks.base".to_string()));
        // a change of the file is read by the next scan and moves the generation
        let before = v.generation;
        std::fs::write(d.join("Tasks.base"), "views:\n  - type: table\n").unwrap();
        v.rescan();
        assert_eq!(v.bases[Path::new("Tasks.base")].text.as_ref(), "views:\n  - type: table\n");
        assert!(v.generation > before);
        // a file over the limit is not read, and says why
        std::fs::write(d.join("Big.base"), vec![b'#'; crate::bases::read::MAX_BYTES + 1]).unwrap();
        v.rescan();
        assert!(v.bases[Path::new("Big.base")].unreadable.as_deref().is_some_and(|w| w.contains("larger")));
        assert!(v.bases[Path::new("Big.base")].text.is_empty());
        // gone: gone from the index
        std::fs::remove_file(d.join("Big.base")).unwrap();
        v.rescan();
        assert!(!v.bases.contains_key(Path::new("Big.base")));
    }

    // spec: VAULT-011
    #[test]
    fn vault_011_a_taken_name_gets_a_number_for_notes_and_drawings_and_nothing_is_overwritten() {
        let (mut v, d) = vault_with("numbered", &[("Name.md", "note"), ("Name.excalidraw", "{}"), ("Name.excalidraw.md", "plugin")]);
        let at = |v: &Vault, name: &str| typed_path(v, Path::new(""), name);
        assert_eq!(at(&v, "Name"), PathBuf::from("Name 1.md"));
        assert_eq!(at(&v, "Name.excalidraw"), PathBuf::from("Name 1.excalidraw"));
        assert_eq!(at(&v, "Name.excalidraw.md"), PathBuf::from("Name 1.excalidraw.md"));
        // the numbered names are taken in turn, the next number is the next free one
        for name in ["Name 1.md", "Name 2.md"] {
            let p = at(&v, "Name");
            assert_eq!(p, PathBuf::from(name));
            v.create_file(crate::git::TreeGuard::shared_test(), &p, "made").unwrap();
        }
        assert_eq!(at(&v, "Name"), PathBuf::from("Name 3.md"));
        // a file is never overwritten, not even when a path is asked for directly
        assert!(v.create_file(crate::git::TreeGuard::shared_test(), Path::new("Name.md"), "other").is_err());
        assert_eq!(fs::read_to_string(d.join("Name.md")).unwrap(), "note");
        assert_eq!(crate::note_props::unstamped(&fs::read_to_string(d.join("Name 1.md")).unwrap()), "made", "a new note has the dates of VAULT-070 besides its text");
    }

    // spec: LINK-011
    #[test]
    fn graph_has_edges() {
        let d = temp_vault("graph");
        crate::userguide::write_demo_vault(&d).unwrap();
        fs::write(d.join("Draft.md"), "Still to do: [[Reading list]]\n").unwrap();
        let v = Vault::open(&d).unwrap();
        let (nodes, edges) = v.graph(true);
        assert!(nodes.iter().any(|n| n.rel.is_none() && n.label == "Reading list"));
        assert!(edges.len() >= 5);
    }

    /// A vault with a note linking outside media, a library folder next to it and a loose file.
    fn outside_fixture(tag: &str) -> (Vault, test_dir::TestDir, PathBuf) {
        let d = temp_vault(tag);
        fs::create_dir_all(d.join("vault")).unwrap();
        fs::create_dir_all(d.join("Videos/2024")).unwrap();
        fs::write(d.join("Videos/2024/a.mp4"), b"x").unwrap();
        fs::write(d.join("loose.png"), b"x").unwrap();
        let uri = crate::media::testdata::file_address(&d.join("loose.png"));
        let note = format!("# Links\n\n![[@Videos/2024/a.mp4]]\n\n[[@Videos/gone.mp3]] and ![x](<{uri}>) and [[@Music/a.mp3]] and [[Real note]]\n");
        fs::write(d.join("vault/Links.md"), note).unwrap();
        fs::write(d.join("vault/Real note.md"), "x").unwrap();
        let mut v = Vault::open(&d.join("vault")).unwrap();
        v.set_libraries(&[Library { name: "Videos".into(), path: d.join("Videos") }]);
        let loose = d.join("loose.png");
        (v, d, loose)
    }

    // spec: MEDIA-014, MEDIA-015
    #[test]
    fn a_link_shows_a_file_of_the_vault_first_then_the_library_then_a_file_address() {
        let (mut v, d, loose) = outside_fixture("media-resolve");
        let from = Path::new("Links.md");
        assert_eq!(v.resolve_media("Real note", Some(from)), Shown::Vault(PathBuf::from("Real note.md")));
        assert_eq!(v.resolve_media("@Videos/2024/a.mp4", Some(from)), Shown::Outside(Outside::Found { abs: d.join("Videos/2024/a.mp4"), kind: crate::media::Kind::Video }));
        let uri = crate::media::testdata::file_address(&loose);
        assert_eq!(v.resolve_media(&uri, Some(from)), Shown::Outside(Outside::Found { abs: loose.clone(), kind: crate::media::Kind::Image }));
        assert_eq!(v.resolve_media("@Music/a.mp3", Some(from)), Shown::Outside(Outside::NoLibrary("Music".into())));
        assert!(matches!(v.resolve_media("@Videos/../x.mp4", Some(from)), Shown::Outside(Outside::LeavesLibrary { .. })));
        assert_eq!(v.resolve_media("No such note", Some(from)), Shown::Nothing);
        assert_eq!(v.resolve_media("@Videos/notes.txt", Some(from)), Shown::Nothing, "a file of another kind is not shown from outside");
        // a file of the vault at that path wins: existing links keep working
        fs::create_dir_all(v.root.join("@Videos/2024")).unwrap();
        fs::write(v.root.join("@Videos/2024/a.mp4"), b"mine").unwrap();
        v.rescan();
        assert_eq!(v.resolve_media("@Videos/2024/a.mp4", Some(from)), Shown::Vault(PathBuf::from("@Videos/2024/a.mp4")));
        // the library of another device: set again, the same link finds the file there
        v.set_libraries(&[Library { name: "VIDEOS".into(), path: d.join("Videos") }]);
        assert!(matches!(v.resolve_media("@videos/2024/b.mp4", Some(from)), Shown::Outside(Outside::Missing { .. })));
        v.set_libraries(&[]);
        assert_eq!(v.resolve_media("@Videos/2024/b.mp4", Some(from)), Shown::Outside(Outside::NoLibrary("Videos".into())));
    }

    // spec: MEDIA-024
    #[test]
    fn a_frame_looks_a_link_up_in_the_background_and_a_job_asks_the_disk() {
        let (v, d, loose) = outside_fixture("media-look");
        let from = Some(Path::new("Links.md"));
        let ctx = eframe::egui::Context::default();
        let looks = crate::media::look::Looks::of(&ctx);
        let gate = std::sync::Arc::new(crate::media::look::tests::Gate::default());
        let g = gate.clone();
        looks.use_stat(move |p| {
            g.pass();
            crate::media::look::Facts::of(p)
        });
        let video = d.join("Videos/2024/a.mp4");
        // the disk is held: a link of the vault and one that needs no disk are answered at once, an outside file is being checked
        assert_eq!(v.look_media(&ctx, "Real note", from), Shown::Vault(PathBuf::from("Real note.md")));
        assert!(matches!(v.look_media(&ctx, "@Music/a.mp3", from), Shown::Outside(Outside::NoLibrary(_))));
        assert_eq!(v.look_media(&ctx, "nothing", from), Shown::Nothing);
        let checking = v.look_media(&ctx, "@Videos/2024/a.mp4", from);
        assert_eq!(checking, Shown::Checking { abs: video.clone(), kind: crate::media::Kind::Video });
        assert_eq!((checking.checking(), checking.file(&v), checking.notice()), (Some(video.as_path()), None, None));
        assert_eq!(v.resolve_media("@Videos/2024/a.mp4", from), Shown::Outside(Outside::Found { abs: video.clone(), kind: crate::media::Kind::Video }), "a job asks the disk itself and does not wait for the look-up");
        // the disk answers: found, and missing
        gate.open();
        let answered = |target: &str| {
            let end = std::time::Instant::now() + test_dir::HANG_GUARD;
            while std::time::Instant::now() < end {
                let shown = v.look_media(&ctx, target, from);
                if shown.checking().is_none() {
                    return shown;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("no answer for {target}");
        };
        assert_eq!(answered("@Videos/2024/a.mp4"), Shown::Outside(Outside::Found { abs: video, kind: crate::media::Kind::Video }));
        assert!(matches!(answered("@Videos/gone.mp3"), Shown::Outside(Outside::Missing { .. })));
        let uri = crate::media::testdata::file_address(&loose);
        assert_eq!(answered(&uri), Shown::Outside(Outside::Found { abs: loose, kind: crate::media::Kind::Image }));
    }

    // spec: MEDIA-014
    #[test]
    fn what_is_shown_is_a_path_and_where_it_is_and_the_words_for_what_is_wrong() {
        let (v, d, _) = outside_fixture("media-shown");
        let from = Some(Path::new("Links.md"));
        let found = v.resolve_media("@Videos/2024/a.mp4", from);
        assert_eq!(found.file(&v), Some((d.join("Videos/2024/a.mp4"), d.join("Videos/2024/a.mp4"))));
        assert_eq!(found.notice(), None);
        let real = v.resolve_media("Real note", from);
        assert_eq!(real.file(&v), Some((PathBuf::from("Real note.md"), v.abs(Path::new("Real note.md")))));
        assert_eq!(real.notice(), None);
        let gone = v.resolve_media("@Videos/gone.mp3", from);
        assert_eq!((gone.file(&v), gone.notice()), (None, Some(format!("Not found: {}", d.join("Videos").join("gone.mp3").display()))));
        assert_eq!(v.resolve_media("@Music/a.mp3", from).notice().as_deref(), Some("Library “Music” is not set up on this device"));
        assert_eq!(v.resolve_media("nothing", from).notice(), None);
    }

    // spec: MEDIA-018, LINK-004
    #[test]
    fn an_outside_link_is_not_red_and_never_a_missing_note() {
        let (v, d, _) = outside_fixture("media-index");
        let from = Some(Path::new("Links.md"));
        for t in ["@Videos/2024/a.mp4", "@Videos/gone.mp3", "@Music/a.mp3"] {
            assert!(v.exists(t, from), "{t} is not red, found or not");
        }
        assert!(!v.exists("No such note", from) && !v.exists("@Videos/notes.txt", from), "other links are red as before");
        let uri = crate::media::testdata::file_address(&d.join("loose.png"));
        assert!(v.exists(&uri, from) && v.exists("file:///nowhere/at/all.mp4", from));
        // outgoing links: the note's links are the note, the outside ones are listed apart
        let out = v.outgoing(Path::new("Links.md"));
        assert_eq!(out.iter().map(|o| o.1.as_str()).collect::<Vec<_>>(), ["Real note"], "no outside link among the notes, found or missing: {out:?}");
        let outside: Vec<String> = v.outgoing_outside(Path::new("Links.md")).into_iter().map(|o| o.1).collect();
        assert_eq!(outside.len(), 4, "{outside:?}");
        assert!(outside.contains(&"@Videos/2024/a.mp4".to_string()) && outside.contains(&"@Videos/gone.mp3".to_string()) && outside.contains(&"@Music/a.mp3".to_string()) && outside.contains(&uri));
        // the graph has no node for them, however it is asked
        let (nodes, edges) = v.graph(true);
        let names: Vec<&str> = nodes.iter().map(|n| n.label.as_str()).collect();
        assert!(!names.iter().any(|n| n.contains("mp4") || n.contains("mp3") || n.contains("file:") || n.contains("png")), "{names:?}");
        assert_eq!(edges.len(), 1, "only the link to the real note");
        // backlinks: nothing in the vault is linked by them
        assert!(v.backlinks(Path::new("Real note.md")).iter().all(|b| b.0 == Path::new("Links.md")));
    }

    // spec: MEDIA-018, LINK-012
    #[test]
    fn an_outside_link_is_never_offered_for_the_automatic_fix_of_path_links() {
        let (mut v, _d, _) = outside_fixture("media-fix");
        // a file of the same name elsewhere in the vault would be a candidate for a red path link
        fs::write(v.root.join("a.mp4"), b"x").unwrap();
        fs::write(v.root.join("Plan.md"), "x").unwrap();
        fs::create_dir_all(v.root.join("Projects")).unwrap();
        fs::write(v.root.join("Projects/Plan.md"), "x").unwrap();
        fs::write(v.root.join("Fix.md"), "![[@Videos/2024/b.mp4]] [[Archive/Plan]]\n![[@Elsewhere/a.mp4]]").unwrap();
        v.rescan();
        assert_eq!(v.fix_candidates("@Elsewhere/a.mp4", Some(Path::new("Fix.md"))), Vec::<PathBuf>::new());
        assert!(v.link_hint("@Elsewhere/a.mp4", Some(Path::new("Fix.md"))).is_none());
        assert_eq!(v.fix_candidates("Archive/Plan", Some(Path::new("Fix.md"))).len(), 2, "a red path link still has its candidates");
        let fixed = v.auto_fix_links(crate::git::TreeGuard::shared_test(), Path::new("Fix.md")).unwrap();
        assert_eq!(fixed, 0, "two candidates for the one, none for the outside links");
        assert_eq!(fs::read_to_string(v.root.join("Fix.md")).unwrap(), "![[@Videos/2024/b.mp4]] [[Archive/Plan]]\n![[@Elsewhere/a.mp4]]");
    }

    // spec: DEV-007
    #[test]
    fn dev_007_the_missing_notes_of_the_graph_come_in_the_order_of_the_notes_that_link_them() {
        let d = temp_vault("graph-order");
        fs::create_dir_all(&d).unwrap();
        for (name, target) in [("A.md", "Zeta"), ("B.md", "Mu"), ("C.md", "Alpha"), ("D.md", "Kappa"), ("E.md", "Beta")] {
            fs::write(d.join(name), format!("see [[{target}]]")).unwrap();
        }
        let v = Vault::open(&d).unwrap();
        for _ in 0..5 {
            let (nodes, _) = v.graph(true);
            let missing: Vec<&str> = nodes.iter().filter(|n| n.rel.is_none()).map(|n| n.label.as_str()).collect();
            assert_eq!(missing, ["Zeta", "Mu", "Alpha", "Kappa", "Beta"]);
        }
    }

    // spec: NET-013, VAULT-005
    #[test]
    fn net_013_the_wait_is_at_least_ten_times_the_last_scan_and_never_below_3_s() {
        let ms = Duration::from_millis;
        assert_eq!(rescan_interval(ms(0)), Duration::from_secs(3));
        assert_eq!(rescan_interval(ms(5)), Duration::from_secs(3));
        assert_eq!(rescan_interval(ms(300)), Duration::from_secs(3), "10 x 0.3 s is exactly 3 s");
        assert_eq!(rescan_interval(ms(301)), ms(3010));
        assert_eq!(rescan_interval(Duration::from_secs(2)), Duration::from_secs(20));
        assert_eq!(rescan_interval(Duration::from_secs(60)), Duration::from_secs(600));
        assert_eq!(rescan_interval(Duration::MAX), Duration::MAX, "no overflow");
    }

    // spec: NET-013, DATA-002, VAULT-005
    #[test]
    fn net_013_a_scan_reads_only_the_files_whose_stamp_changed() {
        let d = temp_vault("scan-reads");
        crate::userguide::write_demo_vault(&d).unwrap();
        let mut v = Vault::open(&d).unwrap();
        let scan = v.scan_input().run();
        assert!(scan.notes.is_empty() && scan.drawings.is_empty(), "nothing changed: nothing is read");
        assert!(!scan.files.is_empty());
        fs::write(d.join("Tasks.md"), "changed [[New]]").unwrap();
        let scan = v.scan_input().run();
        assert_eq!(scan.notes.keys().collect::<Vec<_>>(), vec![Path::new("Tasks.md")], "only the changed note is read");
        assert_eq!(v.apply_scan(scan), Some(vec![PathBuf::from("Tasks.md")]));
        assert_eq!(v.notes[Path::new("Tasks.md")].text, "changed [[New]]");
    }

    // spec: NET-013
    #[test]
    fn net_013_a_scan_from_before_a_rescan_or_from_another_vault_is_stale() {
        let d = temp_vault("scan-stale");
        crate::userguide::write_demo_vault(&d).unwrap();
        let mut v = Vault::open(&d).unwrap();
        fs::write(d.join("Tasks.md"), "outside").unwrap();
        let before = v.generation;
        let scan = v.scan_input().run();
        // anything that scans the vault in between (a create, a rename, a trash) makes it stale
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("Made.md"), "x").unwrap();
        assert!(v.apply_scan(scan).is_none());
        assert_eq!(v.notes[Path::new("Tasks.md")].text, "outside", "the rescan inside create_file read it");
        assert!(v.generation > before && v.notes.contains_key(Path::new("Made.md")));
        let scan = v.scan_input().run();
        let mut other = Vault::open(&d).unwrap();
        assert!(other.apply_scan(scan).is_none(), "another vault of the same folder");
    }

    // spec: NET-013, PERF-024
    #[test]
    fn net_013_a_scan_says_whether_it_brings_anything_the_index_does_not_have() {
        let d = temp_vault("scan-news");
        crate::userguide::write_demo_vault(&d).unwrap();
        let mut v = Vault::open(&d).unwrap();
        // apply a scan, and say what the next one brings
        let apply = |v: &mut Vault| {
            let scan = v.scan_input().run();
            assert!(v.apply_scan(scan).is_some());
        };
        let news = |v: &Vault| v.scan_input().run().is_news();
        apply(&mut v);
        assert!(!news(&v), "nothing changed since the last scan");
        // a note another program wrote, a file that is not read (a picture), a folder, and each of them gone again
        fs::write(d.join("Tasks.md"), "outside, and of another length").unwrap();
        assert!(news(&v), "a changed note");
        apply(&mut v);
        assert!(!news(&v));
        fs::write(d.join("photo.png"), "x").unwrap();
        assert!(news(&v), "a new file that the scan does not read");
        apply(&mut v);
        fs::create_dir(d.join("Empty folder")).unwrap();
        assert!(news(&v), "a new folder");
        apply(&mut v);
        fs::remove_file(d.join("photo.png")).unwrap();
        assert!(news(&v), "a file that went");
        apply(&mut v);
        assert!(!news(&v));
        // the index moved on without a scan being applied: the folder may look as it did then, and the index does not
        v.rescan();
        assert!(news(&v), "the index changed since the print was taken");
    }

    // spec: NET-013
    #[test]
    fn net_013_a_note_saved_after_the_scan_began_keeps_the_saved_text() {
        let d = temp_vault("scan-saved");
        crate::userguide::write_demo_vault(&d).unwrap();
        let mut v = Vault::open(&d).unwrap();
        fs::write(d.join("Tasks.md"), "outside").unwrap();
        let scan = v.scan_input().run();
        let rel = Path::new("Tasks.md");
        let base = Stamp::of("outside");
        assert!(matches!(v.save_checked(crate::git::TreeGuard::shared_test(), rel, "mine", base).unwrap(), Saved::Written(_)));
        let changed = v.apply_scan(scan).expect("the vault itself did not change in structure");
        assert!(changed.is_empty(), "the older read is not applied");
        assert_eq!(crate::note_props::unstamped(&v.notes[rel].text), "mine");
        assert!(v.rescan().is_empty(), "and the index agrees with the disk");
    }

    // spec: VAULT-045, VAULT-046
    #[test]
    fn a_save_writes_created_once_and_modified_only_for_a_body_change() {
        let d = temp_vault("note-props");
        fs::create_dir_all(&d).unwrap();
        let mut v = Vault::open(&d).unwrap();
        let rel = Path::new("N.md");
        let prop = |key: &str| crate::markdown::front_matter_values(&fs::read_to_string(d.join(rel)).unwrap()).into_iter().find(|(k, _)| k == key).map(|(_, v)| v[0].clone());
        // the first save
        let Saved::Written(base) = v.save_checked(crate::git::TreeGuard::shared_test(), rel, "# One\n", Stamp::default()).unwrap() else { panic!("written") };
        let (created, modified) = (prop("created").unwrap(), prop("modified").unwrap());
        assert!(created.contains('T') && crate::note_props::parse_timestamp(&created).is_some(), "{created}");
        assert!(fs::read_to_string(d.join(rel)).unwrap().ends_with("---\n# One\n"));
        assert_eq!(Stamp::of_bytes(&fs::read(d.join(rel)).unwrap()), base, "the stamp is of what is on disk");
        assert_eq!(v.notes[rel].text, fs::read_to_string(d.join(rel)).unwrap(), "the index holds what was written");
        // a second save of the buffer (still without the properties) with a changed body
        let Saved::Written(base) = v.save_checked(crate::git::TreeGuard::shared_test(), rel, "# One\nmore\n", base).unwrap() else { panic!("written") };
        assert_eq!(prop("created").unwrap(), created, "created is never changed");
        assert!(crate::note_props::parse_timestamp(&prop("modified").unwrap()) >= crate::note_props::parse_timestamp(&modified));
        // a front matter only change leaves modified alone
        let before = prop("modified").unwrap();
        let Saved::Written(_) = v.save_checked(crate::git::TreeGuard::shared_test(), rel, "---\npriority: high\n---\n# One\nmore\n", base).unwrap() else { panic!("written") };
        assert_eq!(prop("modified").unwrap(), before);
        assert_eq!(prop("priority").unwrap(), "high");
        assert_eq!(prop("created").unwrap(), created);
    }

    // spec: VAULT-045, VAULT-070
    #[test]
    fn a_note_made_from_the_text_of_another_does_not_inherit_its_created_and_modified_and_gets_its_own_when_made() {
        let d = temp_vault("note-props-seed");
        fs::create_dir_all(&d).unwrap();
        let mut v = Vault::open(&d).unwrap();
        let prop = |name: &str, key: &str| crate::markdown::front_matter_values(&fs::read_to_string(d.join(name)).unwrap()).into_iter().find(|(k, _)| k == key).map(|(_, v)| v[0].clone());
        let source = "---\ntitle: Plan\ncreated: 2020-01-01T00:00:00Z\nmodified: 2020-02-01T00:00:00Z\n---\nbody\n";
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("Copy.md"), source).unwrap();
        let text = fs::read_to_string(d.join("Copy.md")).unwrap();
        assert!(!text.contains("2020-") && text.contains("title: Plan") && text.ends_with("---\nbody\n"), "{text}");
        let (created, modified) = (prop("Copy.md", "created").unwrap(), prop("Copy.md", "modified").unwrap());
        assert!(crate::note_props::parse_timestamp(&created).is_some() && crate::note_props::parse_timestamp(&modified).is_some(), "it has its own when it is made:\n{text}");
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("Only.md"), "---\ncreated: 2020-01-01T00:00:00Z\nmodified: 2020-02-01T00:00:00Z\n---\nbody\n").unwrap();
        assert!(!fs::read_to_string(d.join("Only.md")).unwrap().contains("2020-"));
        // a blank note stays blank, a made note keeps its created: through its first save
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("Blank.md"), "").unwrap();
        assert_eq!(fs::read_to_string(d.join("Blank.md")).unwrap(), "");
        let rel = Path::new("Copy.md");
        v.save_checked(crate::git::TreeGuard::shared_test(), rel, &text, Stamp::of(&text)).unwrap();
        assert_eq!(prop("Copy.md", "created").unwrap(), created);
        // the name prefix and the date: of a source are the created: of a note made now (VAULT-067, VAULT-070)
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("190308_Old.md"), "body\n").unwrap();
        assert_eq!(crate::note_props::parse_timestamp(&prop("190308_Old.md", "created").unwrap()), crate::note_props::parse_timestamp("2019-03-08"));
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("Mail.md"), "---\ntype: email\ndate: 2018-04-05\n---\nHello\n").unwrap();
        assert_eq!(crate::note_props::parse_timestamp(&prop("Mail.md", "created").unwrap()), crate::note_props::parse_timestamp("2018-04-05"));
        // a drawing's text is not touched
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("D.excalidraw.md"), "---\ncreated: 2020\n---\n{}").unwrap();
        assert!(fs::read_to_string(d.join("D.excalidraw.md")).unwrap().contains("created: 2020"), "a drawing is written as it is");
    }

    // spec: VAULT-045, VAULT-046
    #[test]
    fn only_markdown_notes_get_the_properties() {
        let d = temp_vault("note-props-skip");
        fs::create_dir_all(&d).unwrap();
        let mut v = Vault::open(&d).unwrap();
        for (name, text) in [("data.txt", "plain"), ("Sketch.excalidraw.md", "{\"elements\":[]}"), ("empty.md", "")] {
            let rel = Path::new(name);
            v.save_checked(crate::git::TreeGuard::shared_test(), rel, text, Stamp::default()).unwrap();
            assert_eq!(fs::read_to_string(d.join(rel)).unwrap(), text, "{name} is written as it is");
        }
        // a note whose disk bytes are not text has nothing to compare with: no properties
        fs::write(d.join("bin.md"), [0xff, 0xfe, b'x']).unwrap();
        let base = Stamp::of_bytes(&[0xff, 0xfe, b'x']);
        v.save_checked(crate::git::TreeGuard::shared_test(), Path::new("bin.md"), "text", base).unwrap();
        assert_eq!(fs::read_to_string(d.join("bin.md")).unwrap(), "text", "no disk text to compare: written as it is");
    }

    /// Waits until a file written now gets another time than one written before: the clock of file times moves in steps of up to 10 ms
    /// on Linux before 6.13 and about 16 ms on Windows, and a change of the same size within one step has the stamp of the file before it.
    fn a_later_file_time() {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    // spec: NET-023, DATA-002
    #[test]
    fn net_023_a_note_is_as_indexed_only_while_its_stamp_is_the_one_held() {
        let d = temp_vault("as-indexed");
        fs::create_dir_all(d.join("sub")).unwrap();
        fs::write(d.join("N.md"), "aaaa").unwrap();
        fs::write(d.join("sub").join("In.md"), "inside").unwrap();
        fs::write(d.join("Pic.png"), "png").unwrap();
        let mut v = Vault::open(&d).unwrap();
        let (n, inner) = (d.join("N.md"), d.join("sub").join("In.md"));
        assert!(v.note_is_as_indexed(&n) && v.note_is_as_indexed(&inner), "as the scan left them");
        assert!(!v.note_is_as_indexed(&d.join("sub")), "a folder");
        assert!(!v.note_is_as_indexed(&d.join("Pic.png")), "no note");
        assert!(!v.note_is_as_indexed(&d.join("Missing.md")), "unknown");
        assert!(!v.note_is_as_indexed(&std::env::temp_dir().join("elsewhere.md")), "outside the vault");
        assert!(!v.note_is_as_indexed(Path::new("N.md")), "no path of the vault");
        // our own save: the index takes over the stamp
        v.save_checked(crate::git::TreeGuard::shared_test(), Path::new("N.md"), "bbbb", Stamp::of("aaaa")).unwrap();
        assert!(v.note_is_as_indexed(&n));
        // the decision is the scan's: wherever the scan reads the file, this says no
        let before = fs::metadata(&n).unwrap().modified().unwrap();
        let same_time = |path: &Path| fs::File::options().write(true).open(path).unwrap().set_modified(before).unwrap();
        crate::fsutil::write_atomic(&n, b"cccc").unwrap();
        same_time(&n);
        assert!(!v.note_is_as_indexed(&n), "replaced by a file of the same size and time");
        assert_eq!(v.rescan(), vec![PathBuf::from("N.md")]);
        assert!(v.note_is_as_indexed(&n), "taken in by the scan");
        // Windows has no inode change time: an in-place write that keeps size and time is not seen by
        // the stamp (the content stamp of the save, DATA-003, still is), so only Unix proves it
        #[cfg(unix)]
        {
            a_later_file_time();
            fs::write(&n, "dddd").unwrap();
            same_time(&n);
            assert!(!v.note_is_as_indexed(&n), "written in place with the same size and time");
            assert_eq!(v.rescan(), vec![PathBuf::from("N.md")]);
        }
        // a note nobody touched: the scan does not read it either
        assert!(v.note_is_as_indexed(&inner));
        assert!(v.rescan().is_empty());
        // gone, and renamed
        fs::remove_file(&inner).unwrap();
        assert!(!v.note_is_as_indexed(&inner));
        fs::rename(&n, d.join("M.md")).unwrap();
        assert!(!v.note_is_as_indexed(&n) && !v.note_is_as_indexed(&d.join("M.md")), "the new name is not in the index yet");
        // a note that could not be read is read again by every scan
        fs::write(d.join("Bad.md"), [0xff, 0xfe, 0xfd]).unwrap();
        v.rescan();
        assert!(v.notes[Path::new("Bad.md")].unreadable.is_some());
        assert!(!v.note_is_as_indexed(&d.join("Bad.md")));
    }

    // spec: NET-023
    #[test]
    fn net_023_a_save_takes_the_times_the_scan_would_take() {
        let d = temp_vault("save-times");
        fs::create_dir_all(d.join("sub")).unwrap();
        fs::write(d.join("sub").join("N.md"), "aaaa").unwrap();
        let mut v = Vault::open(&d).unwrap();
        let rel = Path::new("sub").join("N.md");
        // an old file time, so that the save moves it
        let old = std::time::SystemTime::now() - Duration::from_secs(3600);
        fs::File::options().write(true).open(d.join(&rel)).unwrap().set_modified(old).unwrap();
        v.rescan();
        v.save_checked(crate::git::TreeGuard::shared_test(), &rel, "bbbbbb", Stamp::of("aaaa")).unwrap();
        let held = (v.file(&rel).unwrap().created, v.file(&rel).unwrap().modified, v.folder_times[Path::new("sub")]);
        assert_ne!(held.1, Some(old), "the save moved the time of the file");
        v.rescan();
        assert_eq!(held, (v.file(&rel).unwrap().created, v.file(&rel).unwrap().modified, v.folder_times[Path::new("sub")]), "the scan after the save has nothing to change");
    }

    // spec: DATA-002
    #[test]
    fn an_outside_change_inside_one_timestamp_tick_is_detected() {
        let d = temp_vault("same-tick");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("N.md"), "aaaa").unwrap();
        let mut v = Vault::open(&d).unwrap();
        let before = fs::metadata(d.join("N.md")).unwrap().modified().unwrap();
        // another program replaces the file with text of the same length, and the file system
        // gives it the same modification time (coarse timestamps)
        crate::fsutil::write_atomic(&d.join("N.md"), b"bbbb").unwrap();
        fs::File::options().write(true).open(d.join("N.md")).unwrap().set_modified(before).unwrap();
        assert_eq!(fs::metadata(d.join("N.md")).unwrap().modified().unwrap(), before);
        assert_eq!(v.rescan(), vec![PathBuf::from("N.md")]);
        assert_eq!(v.notes[Path::new("N.md")].text, "bbbb");
    }

    // spec: VAULT-005, DATA-002
    #[test]
    fn outside_change_is_detected() {
        let d = temp_vault("outside");
        crate::userguide::write_demo_vault(&d).unwrap();
        let mut v = Vault::open(&d).unwrap();
        fs::write(d.join("Tasks.md"), "changed [[New]]").unwrap();
        // force mtime difference on coarse file systems
        if let Some(n) = v.notes.get_mut(Path::new("Tasks.md")).map(Arc::make_mut) {
            n.mtime = None;
        }
        let changed = v.rescan();
        assert_eq!(changed, vec![PathBuf::from("Tasks.md")]);
        assert_eq!(v.notes[Path::new("Tasks.md")].links[0].target, "New");
    }
    /// A vault made of `(path, text)` files.
    // spec: DATA-003, DATA-021, DATA-022
    #[test]
    fn data_003_a_program_that_saves_between_the_check_and_the_replace_loses_nothing() {
        use shale_fsio::fault::{self, Fault, Step};
        let (mut v, d) = vault_with("save-race", &[("N.md", "aaaa")]);
        let n = d.join("N.md");
        // another program saves right after the check of `save_checked` and before the replacing step
        let n2 = n.clone();
        let armed = fault::arm(Step::Exchange, 0, Fault::Run(Box::new(move || fs::write(&n2, "their text").unwrap())));
        let saved = v.save_checked(crate::git::TreeGuard::shared_test(), Path::new("N.md"), "bbbb", Stamp::of("aaaa")).unwrap();
        drop(armed);
        let Saved::Conflict { copy, theirs } = saved else { panic!("a conflict, not {saved:?}") };
        assert_eq!(fs::read_to_string(&n).unwrap(), "their text", "their version stays at the path");
        assert!(fs::read_to_string(d.join(&copy)).unwrap().contains("bbbb"), "mine is in the copy");
        assert_eq!(theirs.unwrap(), "their text");
        assert!(fs::read_dir(&d).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with(".shale-")), "nothing hidden is left");
    }

    // spec: DATA-022, DATA-021
    #[test]
    fn data_022_a_swap_file_that_a_crash_left_is_removed_when_it_equals_the_file_and_else_a_conflict_copy_and_told() {
        use shale_fsio::fault::{self, Fault, Step};
        let (_v, d) = vault_with("settle-swap", &[("N.md", "aaaa"), ("M.md", "mmmm")]);
        // a crash right after the exchange: the old text is under the hidden swap name
        let crash = |name: &str, expect: &[u8], new: &[u8]| {
            let armed = fault::arm(Step::Verify, 0, Fault::Crash);
            let r = fsutil::replace_if_unchanged_in(&d, &d.join(name), Some(expect), new);
            drop(armed);
            r.is_err()
        };
        let hidden = || fs::read_dir(&d).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(shale_fsio::SWAP_PREFIX)).count();
        if !crash("N.md", b"aaaa", b"bbbb") {
            return; // this file system has no exchange: there is no such state
        }
        assert!(crash("M.md", b"mmmm", b"mmmm"));
        assert_eq!(hidden(), 2);
        let later = SystemTime::now() + std::time::Duration::from_secs(3600);
        let told = settle_hidden(crate::git::TreeGuard::shared_test(), &d, later).told;
        assert_eq!(hidden(), 0, "both settled");
        // M.md: the swap held the same text as the file, nothing to tell; N.md: the old text is kept as a copy
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains("N.md"), "{told:?}");
        let copies: Vec<String> = fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("N (conflict ")).collect();
        assert_eq!(copies.len(), 1, "{copies:?}");
        assert_eq!(fs::read_to_string(d.join(&copies[0])).unwrap(), "aaaa");
        assert_eq!(fs::read_to_string(d.join("N.md")).unwrap(), "bbbb");
    }

    // spec: DATA-022, DATA-003
    #[test]
    fn data_022_a_third_version_and_an_undone_exchange_become_conflict_copies_and_nothing_stays_hidden() {
        use shale_fsio::fault::{self, Fault, Step};
        let copies = |d: &Path| -> Vec<String> { fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("N (conflict ")).collect() };
        let hidden = |d: &Path| fs::read_dir(d).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(".shale-")).count();
        // a third writer between the two exchanges
        let (mut v, d) = vault_with("save-third", &[("N.md", "aaaa")]);
        if !shale_fsio::exchange_supported(&d) {
            return;
        }
        let n = d.join("N.md");
        let (n1, n2) = (n.clone(), n.clone());
        let armed = fault::arm(Step::Exchange, 0, Fault::Run(Box::new(move || fs::write(&n1, "theirs").unwrap())));
        fault::also(Step::Exchange, 1, Fault::Run(Box::new(move || fs::write(&n2, "third").unwrap())));
        let saved = v.save_checked(crate::git::TreeGuard::shared_test(), Path::new("N.md"), "bbbb", Stamp::of("aaaa")).unwrap();
        drop(armed);
        assert!(matches!(saved, Saved::Conflict { .. }), "{saved:?}");
        assert_eq!(fs::read_to_string(&n).unwrap(), "theirs");
        let mut texts: Vec<String> = copies(&d).iter().map(|c| fs::read_to_string(d.join(c)).unwrap()).collect();
        texts.sort();
        assert_eq!(texts.len(), 2, "{texts:?}");
        assert!(texts[0].contains("bbbb") && texts[1] == "third", "{texts:?}");
        assert_eq!(hidden(&d), 0);
        // the second exchange fails: our text is at the path, theirs goes back to it, ours is the copy
        let (mut v, d) = vault_with("save-swapped", &[("N.md", "aaaa")]);
        let n = d.join("N.md");
        let n1 = n.clone();
        let armed = fault::arm(Step::Exchange, 0, Fault::Run(Box::new(move || fs::write(&n1, "theirs").unwrap())));
        fault::also(Step::Exchange, 1, Fault::Error);
        let saved = v.save_checked(crate::git::TreeGuard::shared_test(), Path::new("N.md"), "bbbb", Stamp::of("aaaa")).unwrap();
        drop(armed);
        assert!(matches!(saved, Saved::Conflict { .. }), "{saved:?}");
        assert_eq!(fs::read_to_string(&n).unwrap(), "theirs");
        let texts: Vec<String> = copies(&d).iter().map(|c| fs::read_to_string(d.join(c)).unwrap()).collect();
        assert_eq!(texts.len(), 1);
        assert!(texts[0].contains("bbbb"));
        assert_eq!(hidden(&d), 0);
    }

    // spec: DATA-022, DATA-003
    #[test]
    fn data_022_a_third_writer_after_a_failed_second_exchange_leaves_all_three_versions_visible() {
        use shale_fsio::fault::{self, Fault, Step};
        let (mut v, d) = vault_with("save-third-writer", &[("N.md", "aaaa")]);
        if !shale_fsio::exchange_supported(&d) {
            return;
        }
        let n = d.join("N.md");
        // another program saves before the exchange; then the exchange back fails, and a third one saves in the same moment
        let (n1, n2) = (n.clone(), n.clone());
        let armed = fault::arm(Step::Exchange, 0, Fault::Run(Box::new(move || fs::write(&n1, "theirs").unwrap())));
        fault::also(Step::Exchange, 1, Fault::RunThenError(Box::new(move || fs::write(&n2, "third").unwrap())));
        let saved = v.save_checked(crate::git::TreeGuard::shared_test(), Path::new("N.md"), "bbbb", Stamp::of("aaaa")).unwrap();
        drop(armed);
        assert!(matches!(saved, Saved::Conflict { .. }), "{saved:?}");
        assert_eq!(fs::read_to_string(&n).unwrap(), "third", "the path is left alone");
        let names: Vec<String> = fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.starts_with(".shale-")), "nothing hidden: {names:?}");
        let mut copies: Vec<String> = names.iter().filter(|n| n.starts_with("N (conflict ")).map(|c| fs::read_to_string(d.join(c)).unwrap()).collect();
        copies.sort();
        assert_eq!(copies.len(), 2, "{names:?}");
        assert!(copies[0].contains("bbbb") && copies[1] == "theirs", "{copies:?}");
    }

    // spec: DATA-022, DATA-013
    #[test]
    fn data_022_an_empty_hidden_swap_file_is_removed_and_the_texts_left_for_one_note_are_told_once() {
        let d = temp_vault("settle-many");
        // what a share without a rename that never replaces left behind (#1421): empty placeholders and older versions; no target is found by the hash
        let swap = |n: u32, text: &str| fs::write(d.join(format!("{}1-{n}-0-{:016x}-N.md", shale_fsio::SWAP_PREFIX, 0)), text).unwrap();
        swap(1, "");
        swap(2, "");
        swap(3, "version one");
        swap(4, "version two");
        swap(5, "version three");
        let s = settle_hidden(crate::git::TreeGuard::shared_test(), &d, SystemTime::now());
        assert!(s.stuck.is_empty() && !s.young_swaps, "{s:?}");
        assert_eq!(s.told.len(), 1, "{:?}", s.told);
        assert!(s.told[0].contains("N.md") && s.told[0].contains("3 saves"), "{:?}", s.told);
        let names: Vec<String> = fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.starts_with(shale_fsio::SWAP_PREFIX)), "nothing stays hidden: {names:?}");
        let mut texts: Vec<String> = names.iter().filter(|n| n.starts_with("N (conflict ")).map(|n| fs::read_to_string(d.join(n)).unwrap()).collect();
        texts.sort();
        assert_eq!(texts, ["version one", "version three", "version two"], "every text is kept, only the empty files are gone");
        assert_eq!(settle_hidden(crate::git::TreeGuard::shared_test(), &d, SystemTime::now()).told.len(), 0);
    }

    // spec: DATA-022, DATA-013
    #[test]
    fn data_022_a_hidden_file_that_cannot_be_moved_is_tried_again_and_makes_exactly_one_copy() {
        use shale_fsio::fault::{self, Fault, Step};
        let (_v, d) = vault_with("settle-retry", &[("N.md", "aaaa")]);
        let armed = fault::arm(Step::Verify, 0, Fault::Crash);
        let crashed = fsutil::replace_if_unchanged_in(&d, &d.join("N.md"), Some(b"aaaa"), b"bbbb").is_err();
        drop(armed);
        if !crashed {
            return; // no exchange here: there is no such state
        }
        let later = SystemTime::now() + std::time::Duration::from_secs(3600);
        let copies = || fs::read_dir(&d).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("N (conflict ")).count();
        let hidden = || fs::read_dir(&d).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(shale_fsio::SWAP_PREFIX)).count();
        // the move fails at its step: nothing is copied, the file stays hidden, and the person is told where it is
        let armed = fault::arm(Step::Rename, 0, Fault::Error);
        let told = settle_hidden(crate::git::TreeGuard::shared_test(), &d, later).told;
        drop(armed);
        assert_eq!((copies(), hidden()), (0, 1));
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains(shale_fsio::SWAP_PREFIX), "{told:?}");
        // the next run moves it: exactly one copy
        let told = settle_hidden(crate::git::TreeGuard::shared_test(), &d, later).told;
        assert_eq!((copies(), hidden()), (1, 0));
        assert_eq!(told.len(), 1);
        assert_eq!(settle_hidden(crate::git::TreeGuard::shared_test(), &d, later).told.len(), 0);
    }

    // spec: DATA-013, DATA-021, DATA-022
    #[test]
    fn data_013_a_half_renamed_note_whose_name_is_taken_becomes_a_conflict_copy_unless_it_is_the_same_text() {
        let d = temp_vault("settle-taken");
        let hidden = |name: &str| d.join(format!("{}1-2-0-{name}", shale_fsio::CASE_PREFIX));
        fs::write(hidden("same.md"), "text").unwrap();
        fs::write(d.join("same.md"), "text").unwrap();
        fs::write(hidden("other.md"), "mine").unwrap();
        fs::write(d.join("other.md"), "theirs").unwrap();
        fs::create_dir(hidden("Folder")).unwrap();
        fs::write(hidden("Folder").join("a.md"), "a").unwrap();
        fs::create_dir(d.join("Folder")).unwrap();
        let s = settle_hidden(crate::git::TreeGuard::shared_test(), &d, SystemTime::now());
        assert!(s.stuck.is_empty() && !s.young, "{s:?}");
        assert_eq!(s.told.len(), 2, "{:?}", s.told);
        assert!(!hidden("same.md").exists() && !hidden("other.md").exists() && !hidden("Folder").exists(), "nothing stays hidden");
        assert_eq!(fs::read_to_string(d.join("other.md")).unwrap(), "theirs");
        let names: Vec<String> = fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        let other_copy = names.iter().find(|n| n.starts_with("other (conflict ")).expect("a conflict copy of the note");
        assert_eq!(fs::read_to_string(d.join(other_copy)).unwrap(), "mine");
        let folder_copy = names.iter().find(|n| n.starts_with("Folder (conflict ")).expect("a free visible name for the folder");
        assert_eq!(fs::read_to_string(d.join(folder_copy).join("a.md")).unwrap(), "a");
    }

    // spec: NET-001, NET-002, DATA-002
    #[test]
    fn net_002_a_scan_that_missed_a_replace_because_the_mount_kept_the_old_time_finds_it_as_soon_as_the_time_is_right() {
        // an rclone mount shows every old attribute of a replaced file until its upload is done (about the write-back time): the same size, the same
        // time, the same inode and change time, only the bytes differ, so a scan cannot see it (#1425). What it must NOT do is to remember the miss:
        // the next scan finds the change as soon as the attributes are right. A local disk would give the change away by the change time of the
        // write itself, so the stamp the index holds is set to the one the disk shows after the replace (what a scan of such a mount stores for the
        // note it read before)
        let (mut v, d) = vault_with("scan-old-time", &[("N.md", "aaaa")]);
        let n = d.join("N.md");
        let before = fs::metadata(&n).unwrap().modified().unwrap();
        fs::write(&n, "bbbb").unwrap();
        fs::File::options().write(true).open(&n).unwrap().set_modified(before).unwrap();
        let stale = FileStamp::of(&n);
        assert!(stale.is_some(), "the file has a stamp");
        Arc::make_mut(v.notes.get_mut(Path::new("N.md")).unwrap()).mtime = stale;
        assert!(v.rescan().is_empty(), "same size and same time: nothing to see");
        assert!(v.rescan().is_empty(), "and still nothing, a second time");
        assert_eq!(v.notes[Path::new("N.md")].text, "aaaa", "the index still has what it read");
        // the time moves on (the upload is done): the next scan reads the file
        fs::File::options().write(true).open(&n).unwrap().set_modified(before + Duration::from_secs(5)).unwrap();
        assert_eq!(v.rescan(), [PathBuf::from("N.md")], "found at the next scan after the time is right");
        assert_eq!(v.notes[Path::new("N.md")].text, "bbbb");
    }

    fn vault_with(tag: &str, files: &[(&str, &str)]) -> (Vault, test_dir::TestDir) {
        let d = temp_vault(tag);
        for (p, t) in files {
            let abs = d.join(p);
            fs::create_dir_all(abs.parent().unwrap()).unwrap();
            fs::write(abs, t).unwrap();
        }
        (Vault::open(&d).unwrap(), d)
    }

    fn text(v: &Vault, rel: &str) -> String {
        v.notes[Path::new(rel)].text.clone()
    }

    fn res(v: &Vault, target: &str, from: &str) -> Option<String> {
        v.resolve(target, Some(Path::new(from))).map(|p| rel_to_string(&p))
    }

    // spec: LINK-002
    #[test]
    fn name_ties_prefer_same_folder_then_fewest_levels_then_path() {
        let (v, _d) = vault_with("ties", &[("b/Plan.md", ""), ("a/Plan.md", ""), ("x/y/Plan.md", ""), ("x/y/Note.md", ""), ("Top.md", ""), ("q/Note.md", "")]);
        assert_eq!(res(&v, "plan", "x/y/Note.md").as_deref(), Some("x/y/Plan.md"), "same folder first");
        assert_eq!(res(&v, "Plan", "Top.md").as_deref(), Some("a/Plan.md"), "then fewest levels, then path");
        assert_eq!(res(&v, "Plan.md", "Top.md").as_deref(), Some("a/Plan.md"), ".md is ignored");
    }

    const NFC: &str = "Caf\u{e9}";
    const NFD: &str = "Cafe\u{301}";

    // spec: NET-014
    #[test]
    fn net_014_a_link_in_one_normal_form_finds_a_file_named_in_the_other() {
        let (v, _d) = vault_with("nfc-find", &[(&format!("{NFD}.md"), ""), (&format!("Ge{}.md", "\u{e4}"), ""), (&format!("Dir/Na{NFC}.md"), ""), (&format!("{NFC}-dir/Plan.md"), ""), ("Top.md", "")]);
        assert_eq!(res(&v, NFC, "Top.md"), Some(format!("{NFD}.md")), "an NFC link, an NFD file");
        assert_eq!(res(&v, &NFC.to_uppercase(), "Top.md"), Some(format!("{NFD}.md")), "and the letter case is still ignored");
        assert_eq!(res(&v, &format!("{NFC}.md"), "Top.md"), Some(format!("{NFD}.md")), "also with its extension");
        assert_eq!(res(&v, "Gea\u{308}", "Top.md"), Some("Ge\u{e4}.md".into()), "an NFD link, an NFC file");
        assert_eq!(res(&v, &format!("Dir/Na{NFD}"), "Top.md"), Some(format!("Dir/Na{NFC}.md")), "a path with an NFD name");
        assert_eq!(res(&v, &format!("{NFD}-dir/Plan"), "Top.md"), Some(format!("{NFC}-dir/Plan.md")), "a path with an NFD folder");
        assert!(v.exists(NFC, Some(Path::new("Top.md"))));
        assert!(v.files.iter().any(|f| f.rel == Path::new(&format!("{NFD}.md"))), "the name on disk is what it was");
        assert_eq!(v.ambiguity(NFC, None), None);
    }

    // spec: NET-014
    #[test]
    fn net_014_backlinks_and_the_graph_see_a_link_in_the_other_normal_form() {
        let (v, _d) = vault_with("nfc-back", &[(&format!("{NFD}.md"), "x"), ("A.md", &format!("see [[{NFC}]]")), ("B.md", &format!("see [[{NFD}|b]] and [[{NFC}]]"))]);
        let back = v.backlinks(Path::new(&format!("{NFD}.md")));
        let from: Vec<_> = back.iter().map(|(p, _)| rel_to_string(p)).collect();
        assert_eq!(from, ["A.md", "B.md"]);
        assert_eq!(v.outgoing(Path::new("B.md")).len(), 1, "both spellings are one outgoing link");
        assert!(v.outgoing(Path::new("A.md"))[0].2.is_some());
    }

    // spec: NET-014
    #[test]
    fn net_014_a_red_link_in_both_forms_is_one_missing_node_in_the_graph() {
        let (v, _d) = vault_with("nfc-graph", &[("A.md", &format!("[[{NFC}x]] [[{NFD}x]]"))]);
        let (nodes, _) = v.graph(true);
        assert_eq!(nodes.iter().filter(|n| n.rel.is_none()).count(), 1);
    }

    // spec: NET-014
    #[test]
    fn net_014_a_rename_rewrites_links_written_in_the_other_normal_form() {
        let (mut v, _d) = vault_with("nfc-rename", &[(&format!("{NFD}.md"), ""), ("A.md", &format!("[[{NFC}]] and [[{NFD}#H|x]] and [[Other]]")), ("Other.md", "")]);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new(&format!("{NFD}.md")), Path::new("Kaffee.md"), true).unwrap();
        assert_eq!(text(&v, "A.md"), "[[Kaffee]] and [[Kaffee#H|x]] and [[Other]]");
        // and back: the new link text is the file's name as it is on disk
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Kaffee.md"), Path::new(&format!("{NFC}.md")), true).unwrap();
        assert_eq!(text(&v, "A.md"), format!("[[{NFC}]] and [[{NFC}#H|x]] and [[Other]]"));
    }

    // spec: NET-014
    #[test]
    fn net_014_a_move_keeps_a_link_in_the_other_form_working() {
        let (mut v, _d) = vault_with("nfc-move", &[(&format!("{NFD}.md"), ""), ("Dir/Other.md", ""), ("A.md", &format!("[[{NFC}]]"))]);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new(&format!("{NFD}.md")), Path::new(&format!("Dir/{NFD}.md")), true).unwrap();
        assert_eq!(res(&v, NFC, "A.md"), Some(format!("Dir/{NFD}.md")), "a name link still finds it");
        assert_eq!(text(&v, "A.md"), format!("[[{NFC}]]"), "and needs no rewrite");
    }

    // spec: NET-014
    #[test]
    fn net_014_fixing_a_red_path_link_finds_the_file_named_in_the_other_form() {
        let (mut v, _d) = vault_with("nfc-fix", &[(&format!("Sub/{NFD}.md"), ""), ("A.md", &format!("[[Gone/{NFC}]]"))]);
        assert_eq!(v.fix_candidates(&format!("Gone/{NFC}"), Some(Path::new("A.md"))), [PathBuf::from(format!("Sub/{NFD}.md"))]);
        assert_eq!(v.auto_fix_links(crate::git::TreeGuard::shared_test(), Path::new("A.md")).unwrap(), 1);
        assert_eq!(res(&v, &format!("Sub/{NFC}"), "A.md"), Some(format!("Sub/{NFD}.md")));
        assert!(text(&v, "A.md").starts_with("[[Sub/"));
    }

    // spec: NET-014
    #[test]
    fn net_014_two_files_that_differ_only_in_normal_form_are_ambiguous_and_the_first_wins() {
        let d = temp_vault("nfc-twins");
        for (n, t) in [(format!("{NFC}.md"), "nfc"), (format!("{NFD}.md"), "nfd")] {
            fs::write(d.join(n), t).unwrap();
        }
        if fs::read_dir(&d).unwrap().count() < 2 {
            println!("skipped: this file system keeps one file for both normal forms");
            return;
        }
        let v = Vault::open(&d).unwrap();
        // both are listed, none is hidden; the one that sorts first by its path opens, as for case
        let (n, opens) = v.ambiguity(NFC, None).expect("two files share the name");
        assert_eq!(n, 2);
        assert_eq!(opens, PathBuf::from(format!("{NFD}.md")));
        assert_eq!(res(&v, NFC, "Top.md"), Some(format!("{NFD}.md")));
        assert_eq!(res(&v, NFD, "Top.md"), Some(format!("{NFD}.md")), "the same file whatever form the link has");
        assert_eq!(res(&v, &format!("{NFC}.md"), "Top.md"), Some(format!("{NFD}.md")), "a path link too: the first in the list");
        assert_eq!(res(&v, &format!("/{NFC}"), "Top.md"), Some(format!("{NFD}.md")));
        assert!(v.link_hint(NFC, None).is_some_and(|h| h.contains("2 notes are called")));
    }

    // spec: NET-014
    #[test]
    fn net_014_the_key_is_normal_form_then_lower_case_and_ascii_is_left_alone() {
        assert_eq!(name_key(NFD), name_key(NFC));
        assert_eq!(name_key(&NFC.to_uppercase()), name_key(NFD));
        assert_eq!(name_key("Plan/NOTE.md"), "plan/note.md");
        assert_eq!(name_key(""), "");
        assert_ne!(name_key("Cafe"), name_key(NFC), "an accent is still a difference");
    }

    // spec: NET-014
    #[test]
    fn net_014_the_fuzzy_match_of_link_completion_compares_in_normal_form() {
        assert!(markdown::fuzzy_score(NFC, NFD).unwrap() >= 1000, "the same name");
        assert!(markdown::fuzzy_score("caf", NFD).is_some());
        assert!(markdown::fuzzy_score(&format!("{NFD}x"), NFC).is_none());
    }

    // spec: NET-014
    #[test]
    fn net_014_a_mention_in_the_other_normal_form_is_found() {
        let (v, _d) = vault_with("nfc-mention", &[(&format!("{NFD}.md"), ""), ("A.md", &format!("a {NFC} here")), ("B.md", &format!("link [[{NFC}]] only"))]);
        let m = v.unlinked_mentions(Path::new(&format!("{NFD}.md")));
        assert_eq!(m.iter().map(|(p, _)| rel_to_string(p)).collect::<Vec<_>>(), ["A.md"]);
    }

    // spec: LINK-003, LINK-010
    #[test]
    fn path_links_resolve_from_the_root_and_never_fall_back_to_the_name() {
        let (v, d) = vault_with("paths", &[("Projects/Plan.md", ""), ("Projects/Sub/Plan.md", ""), ("Sub/Plan.md", ""), ("Projects/Note.md", ""), ("Top.md", "")]);
        // from the vault root first, even when the linking note's folder has a match too
        assert_eq!(res(&v, "Sub/Plan", "Projects/Note.md").as_deref(), Some("Sub/Plan.md"));
        assert_eq!(res(&v, "projects/plan.md", "Top.md").as_deref(), Some("Projects/Plan.md"), "case and .md");
        assert_eq!(res(&v, "/Projects/Plan", "Top.md").as_deref(), Some("Projects/Plan.md"));
        // the linking note's folder only when the root path does not exist
        assert_eq!(res(&v, "Sub/Plan", "Top.md").as_deref(), Some("Sub/Plan.md"));
        fs::remove_dir_all(d.join("Sub")).unwrap();
        let mut v = v;
        v.rescan();
        assert_eq!(res(&v, "Sub/Plan", "Projects/Note.md").as_deref(), Some("Projects/Sub/Plan.md"));
        // no fallback to the name: `Archive/Plan` is red although notes called Plan exist
        assert_eq!(res(&v, "Archive/Plan", "Top.md"), None);
        assert_eq!(res(&v, "/Sub/Plan", "Projects/Note.md"), None, "a leading / is the vault root only");
    }

    // spec: LINK-003, LINK-010
    #[test]
    fn dot_paths_resolve_relative_to_the_linking_note() {
        let (v, _d) = vault_with("dots", &[("a/b/Note.md", ""), ("a/Other.md", ""), ("a/b/Same.md", ""), ("Same.md", ""), ("Root.md", "")]);
        assert_eq!(res(&v, "../Other", "a/b/Note.md").as_deref(), Some("a/Other.md"));
        assert_eq!(res(&v, "./Same", "a/b/Note.md").as_deref(), Some("a/b/Same.md"));
        assert_eq!(res(&v, "../../Root.md", "a/b/Note.md").as_deref(), Some("Root.md"));
        assert_eq!(res(&v, "./x/../Same", "a/b/Note.md").as_deref(), Some("a/b/Same.md"), "`..` in the middle");
        assert_eq!(res(&v, "../../../Root", "a/b/Note.md"), None, "above the vault is red");
        assert_eq!(res(&v, "./Other", "a/b/Note.md"), None, "no fallback to the name");
        assert_eq!(normalize_path(Path::new("a/b"), "../../.."), None);
    }

    // spec: LINK-008
    #[test]
    fn ambiguous_names_are_explained() {
        let (v, _d) = vault_with("ambig", &[("Projects/Plan.md", ""), ("Archive/Old/Plan.md", ""), ("Solo.md", ""), ("Top.md", "")]);
        let (n, opens) = v.ambiguity("plan", Some(Path::new("Top.md"))).unwrap();
        assert_eq!((n, rel_to_string(&opens).as_str()), (2, "Projects/Plan.md"));
        assert_eq!(v.link_hint("Plan", Some(Path::new("Top.md"))).unwrap(), "2 notes are called “Plan” – opens Projects/Plan");
        assert_eq!(v.ambiguity("Solo", None), None);
        assert_eq!(v.link_hint("Solo", None), None);
        assert_eq!(v.ambiguity("Projects/Plan", None), None, "a path is never ambiguous");
    }

    fn aliased(name: &str, props: &str) -> String {
        format!("---\n{props}\n---\n# {name}\n")
    }

    /// The index of the note as it is, and as a new parse of its text makes it.
    fn index_and_parse(v: &Vault, rel: &Path) -> (Parsed, Parsed) {
        let n = &v.notes[rel];
        (Parsed { links: n.links.clone(), tasks: n.tasks.clone(), tags: n.tags.clone(), tag_counts: n.tag_counts.clone(), resolved: n.resolved.clone(), thread: n.thread.clone() }, v.parse_note(rel).expect("the note reads"))
    }

    // spec: EDIT-194
    #[test]
    fn edit_194_a_key_typed_into_prose_moves_the_index_and_changes_no_name() {
        let text = "# T\nprose line\n- [ ] task\nSee [[B]] and #tag\n[x](B.md) last\n";
        let (mut v, _d) = vault_with("edit194", &[("A.md", text), ("B.md", "b")]);
        let rel = Path::new("A.md");
        let (g, e) = (v.generation, v.index_epoch());
        let typed = text.replace("prose line", "prose xline");
        v.set_note_text(rel, &typed);
        assert_eq!((v.generation, v.index_epoch()), (g + 1, e), "the generation moves, the epoch of the names does not");
        let (idx, fresh) = index_and_parse(&v, rel);
        assert_eq!((&idx.links, &idx.tasks, &idx.tags, &idx.resolved), (&fresh.links, &fresh.tasks, &fresh.tags, &fresh.resolved));
        assert_eq!(idx.links.len(), 2);
        // a line break typed in the prose moves the lines of the tasks
        let broken = typed.replace("prose xline", "prose\nxline");
        v.set_note_text(rel, &broken);
        let (idx, fresh) = index_and_parse(&v, rel);
        assert_eq!((&idx.links, &idx.tasks), (&fresh.links, &fresh.tasks));
        assert_eq!((idx.tasks[0].line, v.index_epoch()), (3, e));
        // a link typed is read, and the names are made again
        v.set_note_text(rel, &broken.replace("last", "last [[A]]"));
        let (idx, fresh) = index_and_parse(&v, rel);
        assert_eq!((&idx.links, &idx.resolved), (&fresh.links, &fresh.resolved));
        assert_eq!(idx.links.len(), 3);
        assert!(v.index_epoch() > e);
    }

    // spec: EDIT-283
    #[test]
    fn edit_283_random_edits_read_by_the_blocks_they_changed_leave_the_index_as_a_new_parse_makes_it() {
        use crate::note_blocks::{Metrics, NoteBlocks};
        let pieces = ["word ", "more ", "x", " ", "é", "\n", "\n\n", "# H\n", "- [ ] t\n", "[[B]]", "[b](B.md)", "#tag ", "#other\n", "```\n", "%%", "<!--", "-->", "$$\n", "---\n", "[[Nope]]\n"];
        let mut seed = 0x0bad_cafe_1234_5678_u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let (mut v, _d) = vault_with("edit283fuzz", &[("A.md", "a"), ("B.md", "b")]);
        let rel = Path::new("A.md");
        let mut text: String = (0..40).map(|_| pieces[next(pieces.len())]).collect();
        v.set_note_text(rel, &text);
        let mut blocks = NoteBlocks::new(&text, 40, Metrics::default());
        for step in 0..800 {
            let old = text.clone();
            let mut at = next(text.len() + 1);
            while !text.is_char_boundary(at) {
                at += 1;
            }
            text.insert_str(at, pieces[next(pieces.len())]);
            if next(4) == 0 && text.len() > 3 {
                let mut a = next(text.len());
                while !text.is_char_boundary(a) {
                    a += 1;
                }
                let b = text[a..].chars().next().map_or(a, |c| a + c.len_utf8());
                text.replace_range(a..b, "");
            }
            blocks.edit(&old, &text);
            v.set_note_text_in(rel, &text, blocks.take_region(), None);
            let (idx, fresh) = index_and_parse(&v, rel);
            assert_eq!((&idx.links, &idx.tasks, &idx.tags, &idx.resolved), (&fresh.links, &fresh.tasks, &fresh.tags, &fresh.resolved), "step {step}: {text:?}");
            assert_eq!(v.notes.get(rel).map(|n| n.text.as_str()), Some(text.as_str()));
            assert_eq!(idx.tag_counts, fresh.tag_counts, "step {step}");
        }
        assert!(v.region_edits > 100, "many of the edits were read by their blocks: {}", v.region_edits);
    }

    // spec: EDIT-194
    #[test]
    fn edit_194_random_keys_leave_the_index_as_a_new_parse_makes_it() {
        let pieces = ["word ", "word ", "more ", "x", "x", " ", "é", "\n", "\n", "# H\n", "- [ ] t\n", "[[B]]", "[b](B.md)", "#tag ", "```\n", "%%", "<!--", "-->", "---\n"];
        let mut seed = 0x1234_5678_9abc_def1_u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let (mut v, _d) = vault_with("edit194fuzz", &[("A.md", "a"), ("B.md", "b")]);
        let rel = Path::new("A.md");
        let mut text: String = (0..30).map(|_| pieces[next(pieces.len())]).collect();
        for _ in 0..600 {
            let mut at = next(text.len() + 1);
            while !text.is_char_boundary(at) {
                at += 1;
            }
            text.insert_str(at, pieces[next(pieces.len())]);
            if next(5) == 0 && text.len() > 3 {
                let mut a = next(text.len());
                while !text.is_char_boundary(a) {
                    a += 1;
                }
                let b = text[a..].chars().next().map_or(a, |c| a + c.len_utf8());
                text.replace_range(a..b, "");
            }
            v.set_note_text(rel, &text);
            let (idx, fresh) = index_and_parse(&v, rel);
            assert_eq!((&idx.links, &idx.tasks, &idx.tags, &idx.resolved), (&fresh.links, &fresh.tasks, &fresh.tags, &fresh.resolved), "{text:?}");
            assert_eq!(idx.thread.is_some(), fresh.thread.is_some());
        }
        assert!(v.plain_edits > 10, "many of the keys were plain: {}", v.plain_edits);
    }

    // spec: VAULT-052
    #[test]
    fn vault_052_titles_follow_the_property_and_the_name_and_stay_in_step_with_edits() {
        let (mut v, _d) = vault_with("titles", &[("261117_Plan.md", "x"), ("T-1.md", &aliased("x", "title: Printer\naliases: [P]")), ("Same.md", &aliased("x", "title: same")), ("Bad.md", &aliased("x", "title: a|b"))]);
        let t = |v: &Vault| v.all_titles().into_iter().map(|(t, p)| (t, p.to_string_lossy().into_owned())).collect::<Vec<_>>();
        assert_eq!(t(&v), [("Plan".to_string(), "261117_Plan.md".to_string()), ("Printer".to_string(), "T-1.md".to_string())], "a title equal to the name and one a link label cannot hold are left out");
        assert_eq!(v.shown_title(Path::new("T-1.md")).as_deref(), Some("Printer"));
        assert_eq!(v.shown_title(Path::new("261117_Plan.md")).as_deref(), Some("Plan"), "no property: the title line of the name");
        assert_eq!(v.shown_title(Path::new("Bad.md")).as_deref(), Some("a|b"), "the property is shown as it is");
        assert_eq!(v.shown_title(Path::new("Nope.md")), None);
        v.set_note_text(Path::new("T-1.md"), "no front matter");
        assert_eq!(v.shown_title(Path::new("T-1.md")).as_deref(), Some("T-1"));
        v.set_note_text(Path::new("T-1.md"), &aliased("x", "title: Scanner"));
        assert_eq!(v.title_property_of(Path::new("T-1.md")), Some("Scanner"));
    }

    // spec: LINK-020
    #[test]
    fn link_020_an_alias_resolves_to_its_note_and_a_note_name_wins() {
        let (v, _d) = vault_with(
            "alias-res",
            &[
                ("Projects/Plan.md", &aliased("Plan", "aliases:\n  - Roadmap\n  - Q4 Ideas")),
                ("Single.md", &aliased("Single", "alias: Only one")),
                ("Roadmap Notes.md", &aliased("x", "aliases: [Plan b]")),
                ("Plan b.md", ""),
                ("Top.md", "[[roadmap]] [[Only one]] [[Q4 Ideas#Heading]] [[Projects/Roadmap]] [[Plan b]]"),
            ],
        );
        let top = Some(Path::new("Top.md"));
        assert_eq!(v.resolve("Roadmap", top), Some(PathBuf::from("Projects/Plan.md")), "case is ignored");
        assert_eq!(v.resolve("Only one", top), Some(PathBuf::from("Single.md")), "`alias:` and one value");
        assert_eq!(v.resolve("Q4 Ideas", top), Some(PathBuf::from("Projects/Plan.md")));
        assert_eq!(v.resolve("Projects/Roadmap", top), None, "an alias is a name, never a path");
        assert_eq!(v.resolve("Plan b", top), Some(PathBuf::from("Plan b.md")), "a note named like the link wins over an alias");
        assert!(v.is_alias_link("roadmap") && v.is_alias_link(" Only one "), "found by an alias");
        assert!(!v.is_alias_link("Plan b") && !v.is_alias_link("Projects/Roadmap") && !v.is_alias_link("Nothing") && !v.is_alias_link(""), "a name, a path, nothing");
        assert!(v.exists("Roadmap", top));
        assert_eq!(v.backlinks(Path::new("Projects/Plan.md")).len(), 1, "a link by an alias is a backlink");
        let out = v.outgoing(Path::new("Top.md"));
        assert_eq!(out[0].2, Some(PathBuf::from("Projects/Plan.md")));
        assert_eq!(v.aliases_of(Path::new("Projects/Plan.md")), ["Roadmap", "Q4 Ideas"]);
    }

    // spec: LINK-020, LINK-008
    #[test]
    fn link_020_two_notes_with_one_alias_are_tied_like_one_name_and_the_tooltip_says_so() {
        let (v, _d) = vault_with("alias-tie", &[("A/One.md", &aliased("One", "aliases: [Shared]")), ("B/Two.md", &aliased("Two", "aliases: [shared]")), ("B/Three.md", &aliased("Three", "aliases: [Three]")), ("B/Link.md", "")]);
        assert_eq!(v.resolve("Shared", Some(Path::new("B/Link.md"))), Some(PathBuf::from("B/Two.md")), "the linking note's folder first");
        assert_eq!(v.resolve("Shared", Some(Path::new("Top.md"))), Some(PathBuf::from("A/One.md")), "then the path");
        assert_eq!(v.link_hint("Shared", Some(Path::new("Top.md"))).unwrap(), "2 notes have the alias “Shared” – opens A/One");
        assert_eq!(v.ambiguity("Shared", None).map(|a| a.0), Some(2));
        assert_eq!(v.link_hint("Three", None), None, "an alias that is the note's own name adds nothing");
    }

    // spec: LINK-020
    #[test]
    fn link_020_editing_the_aliases_changes_what_links_resolve_to() {
        let (mut v, _d) = vault_with("alias-edit", &[("Note.md", &aliased("Note", "aliases: [Old]")), ("Other.md", "[[Old]] [[New]]")]);
        let other = Path::new("Other.md");
        assert_eq!(v.notes[other].resolved, [Some(PathBuf::from("Note.md")), None]);
        v.set_note_text(Path::new("Note.md"), &aliased("Note", "aliases: [New]"));
        assert_eq!(v.notes[other].resolved, [None, Some(PathBuf::from("Note.md"))], "links of other notes are resolved again");
        v.set_note_text(Path::new("Note.md"), "# Note\n");
        assert_eq!(v.notes[other].resolved, [None, None]);
        // a change on disk is seen by a rescan. Same size as the text before, so only its time tells
        a_later_file_time();
        fs::write(v.abs(Path::new("Note.md")), aliased("Note", "aliases: [Old]")).unwrap();
        v.rescan();
        assert_eq!(v.notes[other].resolved, [Some(PathBuf::from("Note.md")), None]);
    }

    // spec: LINK-022
    #[test]
    fn link_022_unlinked_mentions_find_the_aliases_too() {
        let (v, _d) = vault_with(
            "alias-mention",
            &[("Target.md", &aliased("Target", "aliases: [Bullseye, ab]")), ("Says.md", "Nothing.\nThe BULLSEYE is red.\n"), ("Links.md", "See [[Bullseye]] only."), ("Name.md", "the target here"), ("Short.md", "ab ab")],
        );
        let m = v.unlinked_mentions(Path::new("Target.md"));
        let srcs: Vec<_> = m.iter().map(|m| rel_to_string(&m.0)).collect();
        assert_eq!(srcs, ["Name.md", "Says.md"], "{m:?}");
        assert_eq!(m[1].1, [(1, "The BULLSEYE is red.".to_string())]);
    }

    // spec: VAULT-051
    #[test]
    fn vault_051_a_rename_leaves_alias_links_and_a_new_name_that_steals_one_rewrites_it() {
        let (mut v, _d) = vault_with("alias-rename", &[("Plan.md", &aliased("Plan", "aliases: [Roadmap]")), ("Other.md", &aliased("Other", "aliases: [Taken]")), ("Top.md", "[[Roadmap]] [[Taken|t]] [[Plan]]")]);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Plan.md"), Path::new("Strategy.md"), true).unwrap();
        assert_eq!(text(&v, "Top.md"), "[[Roadmap]] [[Taken|t]] [[Strategy]]", "the alias link still finds the note");
        assert_eq!(v.resolve("Roadmap", None), Some(PathBuf::from("Strategy.md")));
        // a note renamed to an alias of another steals the links: they are rewritten to keep their target
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Strategy.md"), Path::new("Taken.md"), true).unwrap();
        assert_eq!(text(&v, "Top.md"), "[[Roadmap]] [[Other|t]] [[Taken]]");
    }

    // spec: VAULT-013, VAULT-016
    #[test]
    fn rename_rewrites_links_by_what_they_resolve_to() {
        let (mut v, _d) = vault_with("byres", &[("Projects/Old.md", ""), ("Archive/Old.md", ""), ("Projects/Index.md", "[[Old]] [[Archive/Old]] [[Projects/Old]] [[ÄRGER]]"), ("Ärger.md", ""), ("Top.md", "[[Projects/Old]] [[ärger|a]]")]);
        // `[[Old]]` in Projects/Index means Projects/Old (same folder); `[[Archive/Old]]` does not
        let changed = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Projects/Old.md"), Path::new("Projects/New.md"), true).unwrap();
        assert_eq!(text(&v, "Projects/Index.md"), "[[New]] [[Archive/Old]] [[Projects/New]] [[ÄRGER]]");
        assert_eq!(text(&v, "Top.md"), "[[Projects/New]] [[ärger|a]]");
        assert_eq!(changed.changed.len(), 2);
        // Unicode case: `[[ÄRGER]]` and `[[ärger]]` point at Ärger.md
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Ärger.md"), Path::new("Groll.md"), true).unwrap();
        assert_eq!(text(&v, "Projects/Index.md"), "[[New]] [[Archive/Old]] [[Projects/New]] [[Groll]]");
        assert_eq!(text(&v, "Top.md"), "[[Projects/New]] [[Groll|a]]");
        // the setting off: nothing is rewritten
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Groll.md"), Path::new("Wut.md"), false).unwrap();
        assert!(text(&v, "Top.md").contains("[[Groll|a]]"));
    }

    // spec: VAULT-016, VAULT-041
    #[test]
    fn rename_keeps_folder_alias_heading_brackets_and_md() {
        let (mut v, _d) = vault_with("keep", &[("Projects/Old.md", ""), ("Top.md", "[[Projects/Old#Goal|the plan]] [[Projects/Old.md]] ![[Projects/Old]] [x](Projects/Old.md#Intro) [y](<Projects/Old.md>) [z](Projects/Old)")]);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Projects/Old.md"), Path::new("Projects/New Plan.md"), true).unwrap();
        assert_eq!(text(&v, "Top.md"), "[[Projects/New Plan#Goal|the plan]] [[Projects/New Plan.md]] ![[Projects/New Plan]] [x](Projects/New%20Plan.md#Intro) [y](<Projects/New Plan.md>) [z](Projects/New%20Plan)");
        let n = &v.notes[Path::new("Top.md")];
        assert!(n.resolved.iter().all(|r| r.as_deref() == Some(Path::new("Projects/New Plan.md"))), "every link still finds the note");
    }

    // spec: VAULT-013, VAULT-041, LINK-001, #1210
    #[test]
    fn link_001_a_link_with_blanks_around_the_bar_resolves_is_a_backlink_and_keeps_its_spacing_on_a_rename() {
        let (mut v, _d) = vault_with("spacedbar", &[("Old.md", "# Goal\n"), ("Top.md", "[[Old | the plan]] [[ Old#Goal | the goal ]] ![[Old | 200]]")]);
        let n = &v.notes[Path::new("Top.md")];
        assert!(n.resolved.iter().all(|r| r.as_deref() == Some(Path::new("Old.md"))), "{:?}", n.resolved);
        let from: Vec<PathBuf> = v.backlinks(Path::new("Old.md")).into_iter().map(|(p, _)| p).collect();
        assert_eq!(from, vec![PathBuf::from("Top.md")]);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Old.md"), Path::new("New Plan.md"), true).unwrap();
        assert_eq!(text(&v, "Top.md"), "[[New Plan | the plan]] [[ New Plan#Goal | the goal ]] ![[New Plan | 200]]");
        assert!(v.notes[Path::new("Top.md")].resolved.iter().all(|r| r.is_some()));
    }

    // spec: LINK-085, VAULT-013, VAULT-016
    #[test]
    fn link_085_a_link_in_a_table_row_is_a_backlink_and_follows_a_rename_and_a_move() {
        let top =
            "intro \r\n<!-- shale-table edit=cells -->\r\n| a | b |\r\n|---|---|\r\n| [[Plan\\|the plan]] | [[Plan#Goal\\|goal]] ![[pic.png\\|300]] [[Plan]] |\r\n| [[Folder/Deep\\|d]] | `[[Plan\\|code]]` |\r\n\r\nafter [[Plan|p]]\r\n";
        let (mut v, _d) = vault_with("tablelink", &[("Plan.md", "# Goal\n"), ("pic.png", ""), ("Folder/Deep.md", ""), ("Top.md", top), ("sub/x", "")]);
        let n = &v.notes[Path::new("Top.md")];
        assert!(n.resolved.iter().all(|r| r.is_some()), "{:?}", n.resolved);
        assert_eq!(v.backlinks(Path::new("Plan.md")).into_iter().map(|(p, _)| p).collect::<Vec<_>>(), vec![PathBuf::from("Top.md")]);
        let tree = crate::git::TreeGuard::shared_test();
        v.rename(tree, Path::new("Plan.md"), Path::new("New Plan.md"), true).unwrap();
        v.rename(tree, Path::new("pic.png"), Path::new("cover.png"), true).unwrap();
        v.move_into(tree, Path::new("Folder/Deep.md"), Path::new("sub")).unwrap();
        let want = top
            .replace("[[Plan\\|the", "[[New Plan\\|the")
            .replace("[[Plan#Goal", "[[New Plan#Goal")
            .replace("pic.png", "cover.png")
            .replace("[[Plan]]", "[[New Plan]]")
            .replace("[[Folder/Deep", "[[sub/Deep")
            .replace("after [[Plan|", "after [[New Plan|");
        assert_eq!(text(&v, "Top.md"), want);
        assert!(v.notes[Path::new("Top.md")].resolved.iter().all(|r| r.is_some()));
        // the grid shows the cells with a plain bar
        let tables = crate::table::find_tables(&want);
        assert_eq!(tables[0].table.rows[0][0], "[[New Plan|the plan]]");
    }

    // spec: VAULT-013, VAULT-041
    #[test]
    fn rename_of_a_picture_pdf_or_attachment_rewrites_embeds_and_links_to_it() {
        let top = "![[img/pic.png]] ![[pic.png|300]] ![[img/pic.png|300x200]] [[pic.png]] ![[doc.pdf#page=2]] [[doc.pdf|the paper]] [a](img/pic.png) ![b](<img/pic.png>) [d](doc.pdf) ![[data.zip]]";
        let (mut v, _d) = vault_with("filelinks", &[("img/pic.png", ""), ("doc.pdf", ""), ("data.zip", ""), ("Top.md", top), ("sub/Deep.md", "![[../img/pic.png]] ![x](../img/pic.png) [y](../doc.pdf)")]);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("img/pic.png"), Path::new("img/photo 1.png"), true).unwrap();
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("doc.pdf"), Path::new("paper.pdf"), true).unwrap();
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("data.zip"), Path::new("data v2.zip"), true).unwrap();
        assert_eq!(
            text(&v, "Top.md"),
            "![[img/photo 1.png]] ![[photo 1.png|300]] ![[img/photo 1.png|300x200]] [[photo 1.png]] ![[paper.pdf#page=2]] [[paper.pdf|the paper]] [a](img/photo%201.png) ![b](<img/photo 1.png>) [d](paper.pdf) ![[data v2.zip]]"
        );
        assert_eq!(text(&v, "sub/Deep.md"), "![[../img/photo 1.png]] ![x](../img/photo%201.png) [y](../paper.pdf)");
        let n = &v.notes[Path::new("Top.md")];
        assert!(n.resolved.iter().all(|r| r.is_some()), "every link and embed still finds its file: {:?}", n.resolved);
    }

    // spec: VAULT-015, VAULT-041
    #[test]
    fn moving_a_picture_and_a_note_with_markdown_links_keeps_them_working() {
        let (mut v, _d) =
            vault_with("mdmove", &[("a/Note.md", "![p](pic.png) ![q](./pic.png) [s](../Root.md) [t](./Sib.md) ![[pic.png]]"), ("a/pic.png", ""), ("Root.md", "![x](a/pic.png) ![[a/pic.png]] [[pic.png]]"), ("a/Sib.md", ""), ("b/x", "")]);
        v.move_into(crate::git::TreeGuard::shared_test(), Path::new("a/pic.png"), Path::new("b")).unwrap();
        // a link by name still finds the picture, so it stays a name; the relative one follows it
        assert_eq!(text(&v, "a/Note.md"), "![p](pic.png) ![q](../b/pic.png) [s](../Root.md) [t](./Sib.md) ![[pic.png]]");
        assert_eq!(text(&v, "Root.md"), "![x](b/pic.png) ![[b/pic.png]] [[pic.png]]");
        v.move_into(crate::git::TreeGuard::shared_test(), Path::new("a/Note.md"), Path::new("b")).unwrap();
        assert_eq!(text(&v, "b/Note.md"), "![p](pic.png) ![q](../b/pic.png) [s](../Root.md) [t](../a/Sib.md) ![[pic.png]]");
        let n = &v.notes[Path::new("b/Note.md")];
        assert!(n.resolved.iter().all(|r| r.is_some()), "{:?}", n.resolved);
    }

    // spec: VAULT-016, VAULT-041, LINK-001
    #[test]
    fn a_markdown_link_with_a_title_resolves_is_a_backlink_and_follows_a_rename_and_a_move() {
        let note = "[a](Target.md \"the title\") [b](<Target.md> 'it\\'s') [c](../Target.md (t)) ![p](pic.png \"pic\") [d](Target.md#Intro 't')";
        let (mut v, _d) = vault_with("mdtitle", &[("Target.md", "# Intro\n"), ("pic.png", ""), ("a/Src.md", note), ("Top.md", "[t](a/../Target.md \"x\")")]);
        // resolved, and so in the backlinks
        let n = &v.notes[Path::new("a/Src.md")];
        assert_eq!(n.links.len(), 5);
        assert!(n.resolved.iter().all(|r| r.is_some()), "{:?}", n.resolved);
        let mut from: Vec<PathBuf> = v.backlinks(Path::new("Target.md")).into_iter().map(|(p, _)| p).collect();
        from.sort();
        assert_eq!(from, vec![PathBuf::from("Top.md"), PathBuf::from("a/Src.md")]);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Target.md"), Path::new("Goal Note.md"), true).unwrap();
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("pic.png"), Path::new("cover.png"), true).unwrap();
        // the targets change, the titles stay as they were
        assert_eq!(text(&v, "a/Src.md"), "[a](Goal%20Note.md \"the title\") [b](<Goal Note.md> 'it\\'s') [c](../Goal%20Note.md (t)) ![p](cover.png \"pic\") [d](Goal%20Note.md#Intro 't')");
        assert!(v.notes[Path::new("a/Src.md")].resolved.iter().all(|r| r.is_some()));
        v.move_into(crate::git::TreeGuard::shared_test(), Path::new("Goal Note.md"), Path::new("a")).unwrap();
        assert!(v.notes[Path::new("a/Src.md")].resolved.iter().all(|r| r.is_some()));
        assert!(text(&v, "a/Src.md").contains(" \"the title\")") && text(&v, "a/Src.md").contains(" 'it\\'s')"), "{}", text(&v, "a/Src.md"));
    }

    // spec: VAULT-016, VAULT-041
    #[test]
    fn links_in_front_matter_properties_follow_a_rename_and_a_move() {
        let fm = "---\nrelated: \"[[Other]]\"\nlinks:\n  - \"[[Other|the other]]\"\n  - \"[[Sub/Third#Part]]\"\ncover: \"[[pic.png]]\"\nplain: [[Other]]\n---\nBody [[Other]]\n";
        let (mut v, _d) = vault_with("fmlinks", &[("Other.md", ""), ("Sub/Third.md", ""), ("pic.png", ""), ("Top.md", fm)]);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Other.md"), Path::new("Second.md"), true).unwrap();
        v.move_into(crate::git::TreeGuard::shared_test(), Path::new("Sub/Third.md"), Path::new("")).unwrap();
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("pic.png"), Path::new("cover.png"), true).unwrap();
        assert_eq!(text(&v, "Top.md"), "---\nrelated: \"[[Second]]\"\nlinks:\n  - \"[[Second|the other]]\"\n  - \"[[Third#Part]]\"\ncover: \"[[cover.png]]\"\nplain: [[Second]]\n---\nBody [[Second]]\n");
    }

    // spec: VAULT-016
    #[test]
    fn rename_keeps_other_links_pointing_where_they_did() {
        // renaming Projects/Draft to Plan would make `[[Plan]]` in Projects/ find it instead of
        // the top-level Plan: that link becomes a path
        let (mut v, _d) = vault_with("steal", &[("Plan.md", ""), ("Projects/Draft.md", ""), ("Projects/Index.md", "[[Plan]] [[Draft]]"), ("Top.md", "[[Draft]] [[Plan]]")]);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Projects/Draft.md"), Path::new("Projects/Plan.md"), true).unwrap();
        assert_eq!(text(&v, "Projects/Index.md"), "[[/Plan]] [[Plan]]");
        // from the top level, `Plan` still finds Plan.md; the renamed note needs its folder
        assert_eq!(text(&v, "Top.md"), "[[Projects/Plan]] [[Plan]]");
        assert_eq!(res(&v, "/Plan", "Projects/Index.md").as_deref(), Some("Plan.md"));
    }

    // spec: VAULT-016
    #[test]
    fn folder_rename_rewrites_links_to_its_contents() {
        let (mut v, _d) = vault_with("folder", &[("Projects/Plan.md", "[[./Sub/Deep]]"), ("Projects/Sub/Deep.md", ""), ("Top.md", "[[Projects/Plan]] [[Plan]] [x](Projects/Sub/Deep.md) [[Projects]]")]);
        let changed = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Projects"), Path::new("Work"), true).unwrap();
        assert_eq!(text(&v, "Top.md"), "[[Work/Plan]] [[Plan]] [x](Work/Sub/Deep.md) [[Projects]]");
        assert_eq!(text(&v, "Work/Plan.md"), "[[./Sub/Deep]]", "relative links inside the folder still work");
        assert_eq!(changed.changed, vec![PathBuf::from("Top.md")]);
    }

    // spec: VAULT-015, VAULT-016
    #[test]
    fn moving_a_note_keeps_its_relative_links_working() {
        let (mut v, _d) = vault_with("relmove", &[("a/Note.md", "[[../Root]] [[./Sib]] [[Sib]] [[a/Sib]]"), ("a/Sib.md", ""), ("Root.md", ""), ("b/Sib.md", "")]);
        let (to, changed) = v.move_into(crate::git::TreeGuard::shared_test(), Path::new("a/Note.md"), Path::new("b")).unwrap();
        assert_eq!(to, PathBuf::from("b/Note.md"));
        // `[[Sib]]` would now find b/Sib: it keeps pointing at a/Sib with a path
        assert_eq!(text(&v, "b/Note.md"), "[[../Root]] [[../a/Sib]] [[a/Sib]] [[a/Sib]]");
        assert_eq!(changed.changed, vec![PathBuf::from("b/Note.md")]);
        // into a deeper folder
        v.create_folder(crate::git::TreeGuard::shared_test(), &VaultPath::parse("c/d").unwrap()).unwrap();
        v.move_into(crate::git::TreeGuard::shared_test(), Path::new("b/Note.md"), Path::new("c/d")).unwrap();
        assert_eq!(text(&v, "c/d/Note.md"), "[[../../Root]] [[../../a/Sib]] [[a/Sib]] [[a/Sib]]");
    }

    // spec: VAULT-014, VAULT-016
    #[test]
    fn rename_never_replaces_an_existing_file_or_folder() {
        let (mut v, d) = vault_with("noreplace", &[("A.md", "a"), ("B.md", "b")]);
        fs::create_dir_all(d.join("Empty")).unwrap();
        assert!(v.rename(crate::git::TreeGuard::shared_test(), Path::new("A.md"), Path::new("B.md"), true).is_err());
        v.rescan();
        assert!(v.rename(crate::git::TreeGuard::shared_test(), Path::new("A.md"), Path::new("Empty"), true).is_err());
        assert_eq!(fs::read_to_string(d.join("B.md")).unwrap(), "b");
        assert_eq!(fs::read_to_string(d.join("A.md")).unwrap(), "a");
    }

    // spec: LINK-012
    #[test]
    fn broken_path_links_with_one_candidate_are_fixed() {
        let (mut v, d) = vault_with("fix1", &[("Projects/Plan.md", ""), ("Notes/Index.md", "[[Archive/Plan#Goal|plan]] [x](../Archive/Plan.md) [[Archive/Gone]] [[Plan]]")]);
        let rel = Path::new("Notes/Index.md");
        assert_eq!(v.fix_candidates("Archive/Plan", Some(rel)), vec![PathBuf::from("Projects/Plan.md")]);
        assert_eq!(v.auto_fix_links(crate::git::TreeGuard::shared_test(), rel).unwrap(), 2);
        assert_eq!(text(&v, "Notes/Index.md"), "[[Projects/Plan#Goal|plan]] [x](../Projects/Plan.md) [[Archive/Gone]] [[Plan]]");
        assert_eq!(fs::read_to_string(d.join(rel)).unwrap(), text(&v, "Notes/Index.md"), "written to disk");
        assert_eq!(v.auto_fix_links(crate::git::TreeGuard::shared_test(), rel).unwrap(), 0, "nothing left to fix");
        assert!(fs::read_dir(d.join("Notes")).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().contains("shale-tmp")), "no temporary file left");
    }

    // spec: LINK-012
    #[test]
    fn broken_path_links_with_several_candidates_are_left_for_the_user() {
        let (mut v, _d) = vault_with("fix2", &[("a/Plan.md", ""), ("b/Plan.md", ""), ("Index.md", "[[Archive/Plan]]")]);
        let rel = Path::new("Index.md");
        assert_eq!(v.auto_fix_links(crate::git::TreeGuard::shared_test(), rel).unwrap(), 0);
        assert_eq!(text(&v, "Index.md"), "[[Archive/Plan]]");
        assert_eq!(v.fix_candidates("Archive/Plan", Some(rel)).len(), 2);
        assert!(v.link_hint("Archive/Plan", Some(rel)).unwrap().contains("Fix link"));
        // the user picks one
        assert_eq!(v.fix_link(crate::git::TreeGuard::shared_test(), rel, "Archive/Plan", Path::new("b/Plan.md")).unwrap(), 1);
        assert_eq!(text(&v, "Index.md"), "[[b/Plan]]");
        assert_eq!(v.fix_candidates("b/Plan", Some(rel)), Vec::<PathBuf>::new());
    }

    fn day() -> PathBuf {
        Path::new(".trash").join(crate::today::today_string())
    }

    fn put(d: &Path, rel: &str, text: &str) {
        let p = d.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fsutil::write_atomic(&p, text.as_bytes()).unwrap();
    }

    // spec: VAULT-017, VAULT-019
    #[test]
    fn trash_keeps_the_original_path_so_same_names_from_different_folders_do_not_mix() {
        let d = temp_vault("trash-origin");
        put(&d, "a/Note.md", "from a\n");
        put(&d, "b/Note.md", "from b\n");
        let mut v = Vault::open(&d).unwrap();
        let ta = v.trash(crate::git::TreeGuard::shared_test(), Path::new("a/Note.md")).unwrap();
        let tb = v.trash(crate::git::TreeGuard::shared_test(), Path::new("b/Note.md")).unwrap();
        assert_eq!(ta, day().join("a/Note.md"));
        assert_eq!(tb, day().join("b/Note.md"));
        assert_eq!(fsutil::read_to_string(d.join(&ta)).unwrap(), "from a\n");
        assert_eq!(fsutil::read_to_string(d.join(&tb)).unwrap(), "from b\n");
        assert!(!d.join("a/Note.md").exists());
    }

    // spec: VAULT-017
    #[test]
    fn trash_takes_a_folder_with_its_content() {
        let d = temp_vault("trash-folder");
        put(&d, "proj/one.md", "1\n");
        put(&d, "proj/deep/two.md", "2\n");
        let mut v = Vault::open(&d).unwrap();
        let t = v.trash(crate::git::TreeGuard::shared_test(), Path::new("proj")).unwrap();
        assert_eq!(t, day().join("proj"));
        assert_eq!(fsutil::read_to_string(d.join(&t).join("one.md")).unwrap(), "1\n");
        assert_eq!(fsutil::read_to_string(d.join(&t).join("deep/two.md")).unwrap(), "2\n");
        assert!(!d.join("proj").exists());
    }

    // spec: VAULT-017
    #[test]
    fn a_name_clash_on_the_same_day_gets_a_number_before_the_extension_and_nothing_is_replaced() {
        let d = temp_vault("trash-clash");
        let mut v = Vault::open(&d).unwrap();
        let mut got = vec![];
        for i in 1..=3 {
            put(&d, "Note.md", &format!("version {i}\n"));
            v.rescan();
            got.push(v.trash(crate::git::TreeGuard::shared_test(), Path::new("Note.md")).unwrap());
        }
        assert_eq!(got, vec![day().join("Note.md"), day().join("Note (2).md"), day().join("Note (3).md")]);
        for (i, t) in got.iter().enumerate() {
            assert_eq!(fsutil::read_to_string(d.join(t)).unwrap(), format!("version {}\n", i + 1));
        }
        // folders: the number goes at the end of the name, even when it has a dot
        for _ in 0..2 {
            put(&d, "v1.2/x.md", "x\n");
            v.rescan();
            v.trash(crate::git::TreeGuard::shared_test(), Path::new("v1.2")).unwrap();
        }
        assert!(d.join(day()).join("v1.2 (2)/x.md").exists());
        // an old entry directly in .trash/ stays where it is
        put(&d, ".trash/Old.md", "old\n");
        put(&d, "Old.md", "new\n");
        v.rescan();
        v.trash(crate::git::TreeGuard::shared_test(), Path::new("Old.md")).unwrap();
        assert_eq!(fsutil::read_to_string(d.join(".trash/Old.md")).unwrap(), "old\n");
        assert_eq!(fsutil::read_to_string(d.join(day()).join("Old.md")).unwrap(), "new\n");
    }

    // spec: VAULT-020, VAULT-019
    #[test]
    fn restore_brings_a_file_back_and_refuses_when_the_place_is_taken() {
        let d = temp_vault("trash-restore");
        put(&d, "a/b/Note.md", "precious\n");
        let mut v = Vault::open(&d).unwrap();
        let t = v.trash(crate::git::TreeGuard::shared_test(), Path::new("a/b/Note.md")).unwrap();
        fs::remove_dir_all(d.join("a")).unwrap(); // the folder is gone too: restore makes it again
        let back = v.restore(crate::git::TreeGuard::shared_test(), &t).unwrap();
        assert_eq!(back, PathBuf::from("a/b/Note.md"));
        assert_eq!(fsutil::read_to_string(d.join(&back)).unwrap(), "precious\n");
        assert!(!d.join(&t).exists());
        assert!(v.notes.contains_key(Path::new("a/b/Note.md")));
        // trash it again, then put something else in its place
        let t2 = v.trash(crate::git::TreeGuard::shared_test(), Path::new("a/b/Note.md")).unwrap();
        assert_eq!(t2, t, "restore moved the first trashed copy away, so the path is free again");
        put(&d, "a/b/Note.md", "newer\n");
        v.rescan();
        let e = v.restore(crate::git::TreeGuard::shared_test(), &t2).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert!(e.to_string().contains("already there"), "{e}");
        assert_eq!(fsutil::read_to_string(d.join("a/b/Note.md")).unwrap(), "newer\n");
        assert_eq!(fsutil::read_to_string(d.join(&t2)).unwrap(), "precious\n");
        // only entries of the dated trash are restored
        assert!(v.restore(crate::git::TreeGuard::shared_test(), Path::new("Note.md")).is_err());
        assert!(v.restore(crate::git::TreeGuard::shared_test(), Path::new(".trash/Old.md")).is_err());
        assert!(v.restore(crate::git::TreeGuard::shared_test(), &day().join("../../x")).is_err());
    }

    /// Make the index believe `rel` is as before: write `text`, then put the old time stamp back,
    /// so a rescan does not read the file again.
    fn change_unnoticed(d: &Path, rel: &str, text: &str) {
        let p = d.join(rel);
        let before = fs::metadata(&p).unwrap().modified().unwrap();
        fs::write(&p, text).unwrap();
        fs::File::options().write(true).open(&p).unwrap().set_modified(before).unwrap();
    }

    // spec: VAULT-016
    #[test]
    fn a_note_changed_after_the_scan_is_not_rewritten_and_is_reported() {
        let (mut v, d) = vault_with("relocate-stale", &[("Target.md", "t\n"), ("A.md", "see [[Target]]\n"), ("B.md", "see [[Target]]\n")]);
        // same time stamp: the rescan after the rename keeps the old text, the check right before
        // writing reads the new one
        change_unnoticed(&d, "B.md", "see [[Target]] +\n");
        let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Target.md"), Path::new("Goal.md"), true).unwrap();
        assert_eq!(done.changed, vec![PathBuf::from("A.md")]);
        assert_eq!(v.failed_rewrites.len(), 1);
        assert_eq!(v.failed_rewrites[0].0, PathBuf::from("B.md"));
        assert!(v.failed_rewrites[0].1.contains("another program"), "{:?}", v.failed_rewrites);
        assert_eq!(fsutil::read_to_string(d.join("B.md")).unwrap(), "see [[Target]] +\n", "the other program's text is kept");
        assert_eq!(fsutil::read_to_string(d.join("A.md")).unwrap(), "see [[Goal]]\n");
    }

    // spec: VAULT-016
    #[cfg(unix)]
    #[test]
    fn a_note_that_cannot_be_read_when_the_links_are_rewritten_is_reported() {
        use std::os::unix::fs::PermissionsExt;
        let (mut v, d) = vault_with("relocate-unreadable", &[("Target.md", "t\n"), ("A.md", "see [[Target]]\n"), ("B.md", "see [[Target]]\n")]);
        fs::set_permissions(d.join("B.md"), fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(d.join("B.md")).is_ok() {
            return; // running as root: permissions do not hold
        }
        let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Target.md"), Path::new("Goal.md"), true).unwrap();
        fs::set_permissions(d.join("B.md"), fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(done.changed, vec![PathBuf::from("A.md")]);
        assert_eq!(v.failed_rewrites.iter().map(|f| f.0.clone()).collect::<Vec<_>>(), vec![PathBuf::from("B.md")]);
        assert_eq!(fsutil::read_to_string(d.join("B.md")).unwrap(), "see [[Target]]\n");
    }

    // spec: VAULT-016
    #[cfg(unix)]
    #[test]
    fn a_drawing_that_cannot_be_written_when_the_links_are_rewritten_is_reported() {
        use std::os::unix::fs::PermissionsExt;
        let (d, mut v) = vault_with_drawings("drawing-rename-fail");
        // a folder that cannot take the temporary file of the atomic write
        fs::create_dir_all(d.join("Locked")).unwrap();
        fs::rename(d.join("Plain.excalidraw"), d.join("Locked/Plain.excalidraw")).unwrap();
        v.rescan();
        fs::set_permissions(d.join("Locked"), fs::Permissions::from_mode(0o500)).unwrap();
        if fs::File::create(d.join("Locked/probe")).is_ok() {
            return; // running as root: permissions do not hold
        }
        let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Notes and links.md"), Path::new("Thoughts.md"), true).unwrap();
        fs::set_permissions(d.join("Locked"), fs::Permissions::from_mode(0o700)).unwrap();
        assert!(done.changed.contains(&PathBuf::from("Plugin.excalidraw.md")), "{done:?}");
        assert!(!done.changed.contains(&PathBuf::from("Locked/Plain.excalidraw")));
        assert_eq!(v.failed_rewrites.iter().map(|f| f.0.clone()).collect::<Vec<_>>(), vec![PathBuf::from("Locked/Plain.excalidraw")]);
        assert!(texts(&v, "Locked/Plain.excalidraw").contains(&"see [[Notes and links]]".to_string()), "the drawing is as it was");
    }

    // spec: VAULT-017
    #[test]
    fn trash_numbers_a_taken_name_on_the_same_day_and_a_missing_item_is_an_error() {
        let d = temp_vault("trash-taken");
        put(&d, "Note.md", "one\n");
        let mut v = Vault::open(&d).unwrap();
        let first = v.trash(crate::git::TreeGuard::shared_test(), Path::new("Note.md")).unwrap();
        put(&d, "Note.md", "two\n");
        v.rescan();
        let second = v.trash(crate::git::TreeGuard::shared_test(), Path::new("Note.md")).unwrap();
        assert_ne!(first, second);
        assert_eq!(fsutil::read_to_string(d.join(&first)).unwrap(), "one\n");
        assert_eq!(fsutil::read_to_string(d.join(&second)).unwrap(), "two\n");
        assert!(v.trash(crate::git::TreeGuard::shared_test(), Path::new("Gone.md")).is_err(), "a missing item is not silently ignored");
    }

    // spec: VAULT-020
    #[test]
    fn restore_of_a_missing_trash_entry_says_so() {
        let d = temp_vault("trash-restore-missing");
        put(&d, "Note.md", "x\n");
        let mut v = Vault::open(&d).unwrap();
        let t = v.trash(crate::git::TreeGuard::shared_test(), Path::new("Note.md")).unwrap();
        v.restore(crate::git::TreeGuard::shared_test(), &t).unwrap();
        assert_eq!(v.restore(crate::git::TreeGuard::shared_test(), &t).unwrap_err().kind(), io::ErrorKind::NotFound, "the entry is gone after the first restore");
    }

    // spec: VAULT-020
    #[test]
    fn restore_brings_a_folder_back_with_its_content() {
        let d = temp_vault("trash-restore-dir");
        put(&d, "proj/deep/two.md", "2\n");
        let mut v = Vault::open(&d).unwrap();
        let t = v.trash(crate::git::TreeGuard::shared_test(), Path::new("proj")).unwrap();
        assert_eq!(v.restore(crate::git::TreeGuard::shared_test(), &t).unwrap(), PathBuf::from("proj"));
        assert_eq!(fsutil::read_to_string(d.join("proj/deep/two.md")).unwrap(), "2\n");
    }

    // spec: VAULT-001
    #[test]
    fn vault_001_opening_a_path_that_does_not_exist_creates_it() {
        let d = temp_vault("vault-001");
        let root = d.join("not/yet/there");
        assert!(!root.exists());
        let v = Vault::open(&root).unwrap();
        assert!(root.is_dir(), "the folder, and the folders above it, are created");
        assert!(v.files.is_empty());
        // an existing folder is opened as it is, with its files
        fs::write(root.join("A.md"), "# A\n").unwrap();
        let v = Vault::open(&root).unwrap();
        assert_eq!(v.files.len(), 1);
        // a path that cannot be made (below a file) is an error
        assert!(Vault::open(&root.join("A.md/inside")).is_err());
    }

    // spec: VAULT-003
    #[test]
    fn vault_003_files_and_folders_starting_with_a_dot_are_ignored() {
        let d = temp_vault("vault-003");
        for dir in [".git", ".obsidian", ".trash", ".shale", ".hidden/deeper", "Visible/.cache", "Visible"] {
            fs::create_dir_all(d.join(dir)).unwrap();
        }
        for file in [".git/config.md", ".obsidian/app.md", ".trash/Old.md", ".shale/state.md", ".hidden/deeper/Note.md", ".dotfile.md", "Visible/.cache/Note.md", "Visible/.private.md", "Shown.md", "Visible/Shown too.md"] {
            fs::write(d.join(file), "x\n").unwrap();
        }
        let v = Vault::open(&d).unwrap();
        let mut files: Vec<String> = v.files.iter().map(|f| rel_to_string(&f.rel)).collect();
        files.sort();
        assert_eq!(files, ["Shown.md", "Visible/Shown too.md"]);
        assert_eq!(v.folders, [PathBuf::from("Visible")], "no folder starting with a dot is listed");
    }

    /// A vault with a folder of notes, a note, and one link of each kind (relative targets, so they hold on every system):
    /// to a note, to a folder outside, to a note outside, in a folder to the folder above it (a loop), and to nothing.
    fn vault_with_links(tag: &str) -> (test_dir::TestDir, test_dir::TestDir) {
        let d = temp_vault(tag);
        let outside = temp_vault(&format!("{tag}-outside"));
        fs::write(outside.join("Elsewhere.md"), "x\n").unwrap();
        fs::create_dir_all(d.join("Real")).unwrap();
        fs::write(d.join("Real/Note.md"), "x\n").unwrap();
        fs::write(d.join("Plain.md"), "x\n").unwrap();
        crate::fsutil::must_link(Path::new("Plain.md"), &d.join("Link to file.md"));
        crate::fsutil::must_link(&outside.join("Elsewhere.md"), &d.join("Link outside.md"));
        crate::fsutil::must_link(&outside, &d.join("Link to folder"));
        crate::fsutil::must_link(Path::new(".."), &d.join("Real/Loop"));
        crate::fsutil::must_link(Path::new("Missing.md"), &d.join("Broken.md"));
        (d, outside)
    }

    // spec: VAULT-007
    #[test]
    fn vault_007_a_link_is_never_followed() {
        let (d, _outside) = vault_with_links("vault-007");
        let v = Vault::open(&d).unwrap();
        let mut files: Vec<String> = v.files.iter().map(|f| rel_to_string(&f.rel)).collect();
        files.sort();
        assert_eq!(files, ["Plain.md", "Real/Note.md"], "no link, to a file or a folder, is a file of the vault, and none is followed");
        assert_eq!(v.folders, [PathBuf::from("Real")], "a link to a folder is no folder of the vault, and its content is not walked");
    }

    // spec: VAULT-008
    #[test]
    fn vault_008_links_are_listed_with_their_target_and_not_followed() {
        let (d, outside) = vault_with_links("vault-008");
        let v = Vault::open(&d).unwrap();
        let listed: Vec<(String, Option<PathBuf>)> = v.links.iter().map(|l| (rel_to_string(&l.rel), l.target.clone())).collect();
        let outside_note = fs::read_link(d.join("Link outside.md")).unwrap();
        let outside_folder = fs::read_link(d.join("Link to folder")).unwrap();
        assert_eq!(
            listed,
            [
                ("Broken.md".to_string(), Some(PathBuf::from("Missing.md"))),
                ("Link outside.md".to_string(), Some(outside_note)),
                ("Link to file.md".to_string(), Some(PathBuf::from("Plain.md"))),
                ("Link to folder".to_string(), Some(outside_folder)),
                ("Real/Loop".to_string(), Some(PathBuf::from(".."))),
            ],
            "every link of the vault, in path order, with the target as written, a broken link and a loop too"
        );
        assert!(outside.join("Elsewhere.md").exists(), "nothing behind a link was touched");
        assert_eq!(v.files.len(), 2, "…and nothing behind a link became a file");
        // a rescan after a link was removed and one added
        fs::remove_file(d.join("Broken.md")).ok();
        fs::remove_dir(d.join("Broken.md")).ok();
        crate::fsutil::must_link(Path::new("Real"), &d.join("Zeta"));
        let mut v = v;
        v.rescan();
        let names: Vec<String> = v.links.iter().map(|l| rel_to_string(&l.rel)).collect();
        assert_eq!(names, ["Link outside.md", "Link to file.md", "Link to folder", "Real/Loop", "Zeta"]);
    }

    // spec: VAULT-008
    #[test]
    fn vault_008_a_link_whose_name_starts_with_a_dot_is_hidden_like_any_file() {
        let d = temp_vault("vault-008-dot");
        fs::write(d.join("Plain.md"), "x\n").unwrap();
        crate::fsutil::must_link(Path::new("Plain.md"), &d.join(".hidden link"));
        let v = Vault::open(&d).unwrap();
        assert!(v.links.is_empty());
    }

    // spec: VAULT-008 (a junction needs no privilege on Windows, a symbolic link does)
    #[cfg(windows)]
    #[test]
    fn vault_008_a_junction_is_listed_and_not_followed() {
        let d = temp_vault("vault-008-junction");
        let outside = temp_vault("vault-008-junction-outside");
        fs::write(outside.join("Elsewhere.md"), "x\n").unwrap();
        fs::write(d.join("Plain.md"), "x\n").unwrap();
        crate::fsutil::must_junction(&outside, &d.join("Junction"));
        let v = Vault::open(&d).unwrap();
        assert_eq!(v.links.iter().map(|l| rel_to_string(&l.rel)).collect::<Vec<_>>(), ["Junction"]);
        assert!(v.links[0].target.is_some(), "the target of a junction can be read");
        assert_eq!(v.files.iter().map(|f| rel_to_string(&f.rel)).collect::<Vec<_>>(), ["Plain.md"], "nothing behind the junction is a file");
        assert!(v.folders.is_empty());
    }

    // spec: SEC-047, VAULT-018
    #[cfg(unix)]
    #[test]
    fn sec_047_nothing_is_written_through_a_linked_folder() {
        let d = temp_vault("sec-047");
        let outside = temp_vault("sec-047-outside");
        std::os::unix::fs::symlink(&*outside, d.join("Linked")).unwrap();
        fs::create_dir_all(d.join(".shale")).unwrap();
        let mut v = Vault::open(&d).unwrap();
        assert!(v.create_file(crate::git::TreeGuard::shared_test(), Path::new("Linked/New.md"), "x\n").is_err());
        assert!(v.create_file(crate::git::TreeGuard::shared_test(), Path::new("Linked/deeper/New.md"), "x\n").is_err());
        assert!(v.create_file_private(crate::git::TreeGuard::shared_test(), Path::new("Linked/New.md"), "x\n").is_err());
        assert_eq!(fs::read_dir(&*outside).unwrap().count(), 0, "nothing reached the folder behind the link");
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("Plain.md"), "x\n").unwrap();
        // the dated trash and the media folder are not reached through a link either
        std::os::unix::fs::symlink(&*outside, d.join(".trash")).unwrap();
        assert!(move_to_trash(crate::git::TreeGuard::shared_test(), &d, Path::new("Plain.md")).is_err());
        std::os::unix::fs::symlink(&*outside, d.join("z_media")).unwrap();
        assert!(crate::media::save_bytes(crate::git::TreeGuard::shared_test(), &d, "a.png", b"x", (2026, 1, 2)).is_err());
        assert_eq!(fs::read_dir(&*outside).unwrap().count(), 0);
        assert!(d.join("Plain.md").exists());
    }

    // spec: SEC-047, VAULT-057, SEC-080
    #[test]
    fn sec_047_a_restore_never_goes_into_git_or_shale_folders() {
        let d = temp_vault("sec-047-restore");
        fs::write(d.join("Hook.md"), "x\n").unwrap();
        let mut v = Vault::open(&d).unwrap();
        let in_trash = v.trash(crate::git::TreeGuard::shared_test(), Path::new("Hook.md")).unwrap();
        for bad in [".git/hooks/pre-commit", "sub/.GIT/hooks/x", "GIT~1/hooks/x", ".Shale/settings.json", ".git./x", ".git /x"] {
            let e = v.restore_to(crate::git::TreeGuard::shared_test(), &in_trash, Path::new(bad)).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput, "{bad}: {e}");
        }
        assert!(d.join(&in_trash).exists(), "it stays in the trash");
        assert!(!d.join(".git").exists());
        assert_eq!(v.restore_to(crate::git::TreeGuard::shared_test(), &in_trash, Path::new("sub/Hook.md")).unwrap(), Path::new("sub/Hook.md"));
        assert!(is_reserved_name("GiT~1") && is_reserved_name(".shale") && !is_reserved_name(".github") && !is_reserved_name("git"));
    }

    // spec: SEC-047, SEC-056, SEC-079
    #[test]
    fn sec_056_an_export_inside_the_vault_is_not_written_through_a_linked_folder_but_one_outside_is_the_persons_own() {
        let d = temp_vault("sec-056-export");
        let behind = temp_vault("sec-056-export-behind");
        if !crate::test_links::link_dir(&behind, &d.join("exports")) {
            return;
        }
        let tree = crate::git::TreeLock::for_vault(&d).hold();
        let a = d.join("exports").join("a.pdf");
        let e = write_export(&d, ExportPlace::InVault(&tree, &a), b"pdf").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
        assert_eq!(fs::read_dir(&*behind).unwrap().count(), 0, "nothing reached the folder behind the link");
        // a place the person chose outside the vault is theirs, links and all
        write_export(&d, ExportPlace::Outside(&behind.join("b.pdf")), b"pdf").unwrap();
        assert_eq!(fs::read(behind.join("b.pdf")).unwrap(), b"pdf");
    }

    // spec: VAULT-010, PAL-028
    #[test]
    fn vault_010_new_note_names_lose_forbidden_characters_dots_and_spaces() {
        // each of the nine characters becomes `-`, NUL too
        assert_eq!(markdown::sanitize_note_name("a\\b:c*d?e\"f<g>h|i\0j"), "a-b-c-d-e-f-g-h-i-j");
        // leading and trailing dots and spaces are removed
        assert_eq!(markdown::sanitize_note_name("  . ..Name. . "), "Name");
        assert_eq!(markdown::sanitize_note_name(".hidden"), "hidden");
        assert_eq!(markdown::sanitize_note_name("in.side"), "in.side", "dots inside stay");
        assert_eq!(markdown::sanitize_note_name(" . . "), "", "nothing left");
        // the same through the path of a new note, where an empty name becomes Untitled
        let d = temp_vault("vault-010");
        let v = Vault::open(&d).unwrap();
        let at = |name: &str| typed_path(&v, Path::new(""), name);
        assert_eq!(at("a\\b:c*d?e\"f<g>h|i\0j"), PathBuf::from("a-b-c-d-e-f-g-h-i-j.md"));
        assert_eq!(at("  ..Name.. "), PathBuf::from("Name.md"));
        assert_eq!(at(""), PathBuf::from("Untitled.md"));
        assert_eq!(at(" . . "), PathBuf::from("Untitled.md"));
        assert_eq!(at("..."), PathBuf::from("Untitled.md"));
    }

    // spec: VAULT-027, VAULT-010, PAL-028
    #[test]
    fn new_note_paths_are_portable_and_within_their_limit() {
        let d = temp_vault("portable-new");
        let mut v = Vault::open(&d).unwrap();
        let name = |p: PathBuf| p.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name(typed_path(&v, Path::new(""), "Plan: v2?")), "Plan- v2-.md");
        assert_eq!(name(typed_path(&v, Path::new(""), "CON")), "CON_.md");
        assert_eq!(name(typed_path(&v, Path::new(""), "Ends with dots...")), "Ends with dots.md");
        assert_eq!(typed_path(&v, Path::new(""), "Dir: a/Sub*: b/Note"), PathBuf::from("Dir- a/Sub-- b/Note.md"), "every part");
        assert_eq!(name(typed_path(&v, Path::new(""), "Zeichnung: 1.excalidraw")), "Zeichnung- 1.excalidraw");
        assert_eq!(name(typed_path(&v, Path::new(""), "Plan.excalidraw.md")), "Plan.excalidraw.md");
        // typed names: 200 bytes with the extension, Shale's own: 127
        let long = "ü".repeat(300);
        let typed = typed_path(&v, Path::new(""), &long);
        assert!(name(typed.clone()).len() <= 200 && name(typed).len() > 190);
        let made = v.new_note_path_max(Path::new(""), &long, crate::fsutil::MADE_NAME_MAX);
        assert!(name(made.clone()).len() <= 127 && name(made).ends_with("ü.md"));
        // a number for a taken name still fits
        let first = v.new_note_path_max(Path::new(""), &long, 127);
        v.create_file(crate::git::TreeGuard::shared_test(), &first, "").unwrap();
        let second = v.new_note_path_max(Path::new(""), &long, 127);
        assert_ne!(first, second);
        assert!(name(second.clone()).len() <= 127 && name(second).ends_with(" 1.md"));
    }
    // spec: PERF-002
    #[test]
    fn perf_002_file_finds_what_the_linear_search_finds_through_every_change() {
        let (mut v, d) = vault_with("perf2-file", &[("A.md", "a"), ("Folder/B.md", "b"), ("folder/c.md", "c"), ("z.png", "x")]);
        let check = |v: &Vault| {
            for f in &v.files {
                assert_eq!(v.file(&f.rel).map(|e| e.rel.clone()), Some(f.rel.clone()), "{:?}", f.rel);
            }
            assert!(v.file(Path::new("nothing.md")).is_none());
            assert!(v.file(Path::new("")).is_none());
        };
        check(&v);
        // a new file in the middle moves the ones after it
        fs::write(d.join("B2.md"), "new").unwrap();
        v.rescan();
        check(&v);
        assert!(v.file(Path::new("B2.md")).is_some());
        // a file that goes
        fs::remove_file(d.join("A.md")).unwrap();
        v.rescan();
        check(&v);
        assert!(v.file(Path::new("A.md")).is_none());
        // a rename through the vault
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("B2.md"), Path::new("Folder/Moved.md"), true).unwrap();
        check(&v);
        assert!(v.file(Path::new("B2.md")).is_none() && v.file(Path::new("Folder/Moved.md")).is_some());
        // an unchanged rescan changes nothing
        let g = v.generation;
        v.rescan();
        assert_eq!(v.generation, g);
        check(&v);
    }

    // spec: PERF-002
    #[test]
    fn perf_002_the_file_list_and_the_lists_made_of_it_keep_their_order() {
        let (v, _d) = vault_with("perf2-order", &[("b.md", "- [ ] one\n- [x] two"), ("A.md", "- [ ] three"), ("Ä.md", "x"), ("c/D.md", "[[b]] [[A]]\n- [ ] four"), ("e.md", "[[b]]")]);
        let names: Vec<String> = v.files.iter().map(|f| rel_to_string(&f.rel)).collect();
        let mut expected = names.clone();
        expected.sort_by_key(|n| n.to_lowercase());
        assert_eq!(names, expected, "files sorted by their lower-case path");
        let tasks: Vec<(String, usize, bool)> = v.all_tasks().into_iter().map(|(p, t)| (rel_to_string(&p), t.line, t.done)).collect();
        assert_eq!(tasks, [("A.md".to_string(), 0, false), ("b.md".into(), 0, false), ("b.md".into(), 1, true), ("c/D.md".into(), 1, false)]);
        let back: Vec<String> = v.backlinks(Path::new("b.md")).into_iter().map(|(p, _)| rel_to_string(&p)).collect();
        assert_eq!(back, ["c/D.md", "e.md"]);
    }
    // spec: TASK-008
    #[test]
    fn task_008_notes_below_a_template_folder_are_no_tasks() {
        let (v, _d) = vault_with(
            "task008",
            &[
                ("templates/notes/Todo.md", "- [ ] {{prompt:Todo}}\n"),
                ("templates/notes/Examples/Meeting.md", "## Action items\n- [ ] \n"),
                ("templates/tex/mine/Doc.md", "- [ ] {{title}}\n"),
                ("templates/other.md", "- [ ] outside the template folders\n"),
                ("Real.md", "- [ ] real\n"),
            ],
        );
        let tasks: Vec<(String, String)> = v.all_tasks().into_iter().map(|(p, t)| (rel_to_string(&p), t.text)).collect();
        assert_eq!(tasks, [("Real.md".to_string(), "real".to_string()), ("templates/other.md".into(), "outside the template folders".into())]);
        assert_eq!(v.open_tasks_outside(None), 2);
        assert_eq!(v.open_tasks_outside(Some(Path::new("Real.md"))), 1);
        assert_eq!(v.open_tasks_in(Path::new("templates/notes/Todo.md")), 0);
        assert_eq!(v.open_tasks_in(Path::new("templates/tex/mine/Doc.md")), 0);
        assert_eq!(v.open_tasks_in(Path::new("Real.md")), 1);
    }
    // spec: EDIT-157
    #[test]
    fn edit_157_the_index_has_no_tag_and_no_task_of_a_comment() {
        let (v, _d) = vault_with("edit157-index", &[("a.md", "#kept %%#hidden%%\n- [ ] shown\n%%\n- [ ] secret\n%%\n")]);
        let tags: Vec<String> = v.all_tags().into_iter().map(|(t, _)| t).collect();
        assert!(tags.iter().any(|t| t == "kept") && !tags.iter().any(|t| t == "hidden"), "{tags:?}");
        let tasks: Vec<String> = v.all_tasks().into_iter().map(|(_, t)| t.text).collect();
        assert_eq!(tasks, ["shown"]);
    }
    // spec: PERF-008
    #[test]
    fn perf_008_a_big_vault_parsed_on_several_threads_has_the_index_of_one_note_at_a_time() {
        let n = PARALLEL_FROM * 2 + 7;
        let files: Vec<(String, String)> = (0..n)
            .map(|i| (format!("d{}/Note {i}.md", i % 5), format!("---\ntags: [t{}]\n---\n# Note {i}\nSee [[Note {}]] and [[Note {}|x]] #tag{} and [[Missing {i}]]\n- [ ] task {i}\n- [x] done {i}\n", i % 3, (i + 1) % n, (i * 7) % n, i % 11)))
            .collect();
        let refs: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
        let (mut v, _d) = vault_with("perf8-parse", &refs);
        let snapshot = |v: &Vault| {
            let mut all: Vec<_> =
                v.notes.iter().map(|(k, n)| (k.clone(), n.links.iter().map(|l| l.target.clone()).collect::<Vec<_>>(), n.resolved.clone(), n.tasks.iter().map(|t| (t.line, t.done)).collect::<Vec<_>>(), n.tags.clone())).collect();
            all.sort();
            all
        };
        let parallel = snapshot(&v);
        assert_eq!(parallel.len(), n);
        assert!(parallel.iter().all(|(_, l, r, t, tags)| l.len() == 3 && r.len() == 3 && t.len() == 2 && !tags.is_empty()));
        assert!(parallel.iter().all(|(_, _, r, _, _)| r.iter().filter(|x| x.is_none()).count() == 1), "one link of three is to a missing note");
        // the same index one note at a time
        let keys: Vec<PathBuf> = v.notes.keys().cloned().collect();
        for k in &keys {
            v.reparse(k);
        }
        assert_eq!(snapshot(&v), parallel);
    }

    /// A vault with `Plan.md` and its Syncthing copy in `Work/`, an orphan copy, and a note linking `Plan`.
    fn conflict_vault(tag: &str) -> (test_dir::TestDir, Vault) {
        let d = temp_vault(tag);
        fs::create_dir_all(d.join("Work")).unwrap();
        fs::write(d.join("Work/Plan.md"), "# Plan\n- [ ] ship #alpha\nzebrafish original\n").unwrap();
        fs::write(d.join("Work/Plan.sync-conflict-20261121-142440-7JJWLPP.md"), "# Plan\n- [ ] copytask #beta [[Other]]\nzebrafish copy\n").unwrap();
        fs::write(d.join("Work/Lost (conflict 2026-11-21 1424).md"), "orphan text\n").unwrap();
        fs::write(d.join("Other.md"), "see [[Plan]] and [[Plan.sync-conflict-20261121-142440-7JJWLPP]]\n").unwrap();
        let v = Vault::open(&d).unwrap();
        (d, v)
    }

    // spec: NET-015
    #[test]
    fn net_015_a_copy_is_paired_with_its_original_in_the_same_folder() {
        let (d, v) = conflict_vault("net015-pair");
        let copy = Path::new("Work/Plan.sync-conflict-20261121-142440-7JJWLPP.md");
        let c = v.conflict_of(copy).unwrap();
        assert_eq!((c.client, c.original.as_deref()), (crate::conflict::Client::Syncthing, Some(Path::new("Work/Plan.md"))));
        let lost = v.conflict_of(Path::new("Work/Lost (conflict 2026-11-21 1424).md")).unwrap();
        assert_eq!((lost.client, lost.original.clone()), (crate::conflict::Client::Shale, None), "no original: an orphan");
        assert!(v.conflict_of(Path::new("Work/Plan.md")).is_none() && v.conflict_of(Path::new("Other.md")).is_none());
        assert!(v.is_shadow_copy(copy) && !v.is_shadow_copy(Path::new("Work/Lost (conflict 2026-11-21 1424).md")));
        assert_eq!(v.copies_of(Path::new("Work/Plan.md")), [copy.to_path_buf()]);
        assert!(v.copies_of(Path::new("Other.md")).is_empty() && v.copies_of(Path::new("Work/Lost.md")).is_empty());
        // a text put in the trash keeps its name with a label, and a second one a number
        let first = v.trash_text(crate::git::TreeGuard::shared_test(), Path::new("Work/Plan.md"), "before", "one").unwrap();
        let second = v.trash_text(crate::git::TreeGuard::shared_test(), Path::new("Work/Plan.md"), "before", "two").unwrap();
        assert!(first.starts_with(TRASH_DIR) && first.ends_with("Work/Plan (before).md") && second.ends_with("Work/Plan (before 2).md"), "{first:?} {second:?}");
        assert_eq!((fs::read_to_string(v.abs(&first)).unwrap(), fs::read_to_string(v.abs(&second)).unwrap()), ("one".to_string(), "two".to_string()));
        // the original in another folder is no original
        fs::create_dir_all(d.join("Elsewhere")).unwrap();
        fs::write(d.join("Elsewhere/Plan.md"), "x").unwrap();
        fs::remove_file(d.join("Work/Plan.md")).unwrap();
        let mut v = v;
        v.rescan();
        assert_eq!(v.conflict_of(copy).unwrap().original, None);
    }

    // spec: NET-015
    #[test]
    fn net_015_a_copy_with_an_original_is_left_out_of_links_graph_search_tasks_and_tags() {
        let (_d, v) = conflict_vault("net015-exclude");
        let copy = Path::new("Work/Plan.sync-conflict-20261121-142440-7JJWLPP.md");
        // links name the original; a link to the copy's own name finds nothing
        assert_eq!(v.resolve("Plan", None), Some(PathBuf::from("Work/Plan.md")));
        assert_eq!(v.resolve("Plan.sync-conflict-20261121-142440-7JJWLPP", None), None);
        assert_eq!(v.resolve("Work/Plan.sync-conflict-20261121-142440-7JJWLPP", None), None);
        assert_eq!(v.ambiguity("Plan", None), None);
        // the copy's own links are not backlinks, and it has no backlinks
        assert!(v.backlinks(Path::new("Other.md")).is_empty());
        assert_eq!(v.backlinks(Path::new("Work/Plan.md")).len(), 1);
        let (nodes, edges) = v.graph(true);
        assert!(!nodes.iter().any(|n| n.rel.as_deref() == Some(copy)), "not in the graph");
        assert!(nodes.iter().any(|n| n.rel.as_deref() == Some(Path::new("Work/Lost (conflict 2026-11-21 1424).md"))), "an orphan is");
        assert_eq!(edges.len(), 2, "Other to Plan, and to the missing name of the copy, nothing from the copy");
        assert!(v.unlinked_mentions(Path::new("Work/Plan.md")).iter().all(|(p, _)| p != copy));
        let tasks: Vec<String> = v.all_tasks().into_iter().map(|(_, t)| t.text).collect();
        assert_eq!(tasks.len(), 1, "{tasks:?}");
        let tags: Vec<String> = v.all_tags().into_iter().map(|(t, _)| t).collect();
        assert!(tags.iter().any(|t| t.contains("alpha")) && !tags.iter().any(|t| t.contains("beta")), "{tags:?}");
        let hits = crate::search_all::note_hits(&v, &crate::search_all::Query::picker("zebrafish"));
        assert_eq!(hits.len(), 1, "only the original is found");
        assert!(!crate::search_all::note_hits(&v, &crate::search_all::Query::picker("orphan")).is_empty());
    }

    // ---------------------------------------------------------------- VAULT-049: formula SVGs follow their note

    /// The text of a formula SVG of `tex` made in the note `note`.
    fn formula_text(tex: &str, note: &str) -> String {
        String::from_utf8(crate::math::svg::write(tex, false, note).unwrap()).unwrap()
    }

    fn source_of(v: &Vault, rel: &str) -> String {
        crate::math::svg::read(&fs::read(v.abs(Path::new(rel))).unwrap()).unwrap().source
    }

    const SVG1: &str = "z_media/2026/11/261125_Thesis formula 1.svg";

    // spec: VAULT-049
    #[test]
    fn vault_049_renaming_a_note_renames_its_formula_svgs_rewrites_the_links_and_sets_source() {
        let f2 = formula_text("y", "Notes/Thesis.md");
        let (mut v, d) = vault_with(
            "v049rename",
            &[
                ("Notes/Thesis.md", "Eq ![[261125_Thesis formula 1.svg]] and ![[z_media/2026/11/261125_Thesis formula 2.svg|50]]"),
                ("Other.md", "[[z_media/2026/11/261125_Thesis formula 1.svg]] and ![x](z_media/2026/11/261125_Thesis%20formula%201.svg)"),
                (SVG1, &formula_text("x^2", "Notes/Thesis.md")),
                ("z_media/2026/11/261125_Thesis formula 2.svg", &f2),
            ],
        );
        let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Notes/Thesis.md"), Path::new("Notes/Essay.md"), true).unwrap();
        assert!(done.formula_failures.is_empty(), "{:?}", done.formula_failures);
        let (n1, n2) = ("z_media/2026/11/261125_Essay formula 1.svg", "z_media/2026/11/261125_Essay formula 2.svg");
        assert!(v.abs(Path::new(n1)).is_file() && v.abs(Path::new(n2)).is_file());
        assert!(!v.abs(Path::new(SVG1)).exists(), "the old name is gone");
        assert_eq!(source_of(&v, n1), "Notes/Essay.md");
        assert_eq!(source_of(&v, n2), "Notes/Essay.md");
        assert_eq!(text(&v, "Notes/Essay.md"), "Eq ![[261125_Essay formula 1.svg]] and ![[z_media/2026/11/261125_Essay formula 2.svg|50]]");
        assert_eq!(text(&v, "Other.md"), "[[z_media/2026/11/261125_Essay formula 1.svg]] and ![x](z_media/2026/11/261125_Essay%20formula%201.svg)");
        assert_eq!(done.formulas, vec![PathBuf::from(n1), PathBuf::from(n2)]);
        // the TeX is untouched and the index knows the new files
        assert_eq!(v.formulas[Path::new(n1)].svg.as_ref().unwrap().tex, "x^2");
        assert!(!v.formulas.contains_key(Path::new(SVG1)));
        let _ = fs::remove_dir_all(&d);
    }

    // spec: VAULT-049
    #[test]
    fn vault_049_moving_a_note_with_the_same_name_changes_only_source() {
        let (mut v, d) = vault_with("v049move", &[("Notes/Thesis.md", "![[261125_Thesis formula 1.svg]]"), ("Archive/x.md", ""), (SVG1, &formula_text("x", "Notes/Thesis.md"))]);
        let before = fs::read(v.abs(Path::new(SVG1))).unwrap();
        let (to, done) = v.move_into(crate::git::TreeGuard::shared_test(), Path::new("Notes/Thesis.md"), Path::new("Archive")).unwrap();
        assert_eq!(to, PathBuf::from("Archive/Thesis.md"));
        assert!(v.abs(Path::new(SVG1)).is_file(), "the name is the same");
        assert_eq!(source_of(&v, SVG1), "Archive/Thesis.md");
        assert_eq!(done.formulas, vec![PathBuf::from(SVG1)]);
        assert_eq!(text(&v, "Archive/Thesis.md"), "![[261125_Thesis formula 1.svg]]");
        // nothing but the source changed
        let after = String::from_utf8(fs::read(v.abs(Path::new(SVG1))).unwrap()).unwrap();
        assert_eq!(after, String::from_utf8(before).unwrap().replace("source=\"Notes/Thesis.md\"", "source=\"Archive/Thesis.md\""));
        let _ = fs::remove_dir_all(&d);
    }

    // spec: VAULT-049
    #[test]
    fn vault_049_a_rename_into_another_folder_with_a_new_name_does_both() {
        let (mut v, d) = vault_with("v049both", &[("A/Thesis.md", "![[261125_Thesis formula 1.svg]]"), ("B/x.md", ""), (SVG1, &formula_text("x", "A/Thesis.md"))]);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("A/Thesis.md"), Path::new("B/Paper.md"), true).unwrap();
        assert_eq!(source_of(&v, "z_media/2026/11/261125_Paper formula 1.svg"), "B/Paper.md");
        assert_eq!(text(&v, "B/Paper.md"), "![[261125_Paper formula 1.svg]]");
        let _ = fs::remove_dir_all(&d);
    }

    // spec: VAULT-049
    #[test]
    fn vault_049_renaming_a_folder_updates_every_note_in_it() {
        let (mut v, d) = vault_with(
            "v049folder",
            &[
                ("Work/Thesis.md", "![[261125_Thesis formula 1.svg]]"),
                ("Work/Deep/Notes.md", "![[261125_Notes formula 1.svg]]"),
                ("Top.md", "![[261125_Thesis formula 1.svg]] ![[261125_Notes formula 1.svg]]"),
                (SVG1, &formula_text("a", "Work/Thesis.md")),
                ("z_media/2026/11/261125_Notes formula 1.svg", &formula_text("b", "Work/Deep/Notes.md")),
            ],
        );
        let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Work"), Path::new("Job"), true).unwrap();
        assert!(done.formula_failures.is_empty(), "{:?}", done.formula_failures);
        assert_eq!(source_of(&v, SVG1), "Job/Thesis.md");
        assert_eq!(source_of(&v, "z_media/2026/11/261125_Notes formula 1.svg"), "Job/Deep/Notes.md");
        // the folder's name is no part of a formula's name: the files keep their names, the links stay
        assert_eq!(text(&v, "Top.md"), "![[261125_Thesis formula 1.svg]] ![[261125_Notes formula 1.svg]]");
        assert_eq!(done.formulas.len(), 2);
        let _ = fs::remove_dir_all(&d);
    }

    // spec: VAULT-049
    #[test]
    fn vault_049_a_formula_inside_the_renamed_folder_follows_with_its_note() {
        // the formula SVG itself lives in the renamed folder, and so does its note
        let (mut v, d) = vault_with("v049inside", &[("Work/Thesis.md", "![[Work/261125_Thesis formula 1.svg]]"), ("Work/261125_Thesis formula 1.svg", &formula_text("a", "Work/Thesis.md"))]);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Work"), Path::new("Job"), true).unwrap();
        assert_eq!(source_of(&v, "Job/261125_Thesis formula 1.svg"), "Job/Thesis.md");
        assert_eq!(text(&v, "Job/Thesis.md"), "![[Job/261125_Thesis formula 1.svg]]");
        let _ = fs::remove_dir_all(&d);
    }

    // spec: VAULT-049
    #[test]
    fn vault_049_only_the_formulas_of_the_renamed_note_are_touched() {
        let plain = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"4\" height=\"4\"><rect width=\"4\" height=\"4\"/></svg>";
        let other = formula_text("o", "Other.md");
        let named_like = "z_media/2026/11/261125_Thesis formula 3.svg";
        let (mut v, d) = vault_with(
            "v049only",
            &[
                ("Thesis.md", "![[261125_Thesis formula 1.svg]]"),
                ("Other.md", "![[261125_Other formula 1.svg]] ![[Thesis plain.svg]] ![[261125_Thesis formula 3.svg]]"),
                ("z_media/2026/11/261125_Thesis formula 1.svg", &formula_text("x", "Thesis.md")),
                ("z_media/2026/11/261125_Other formula 1.svg", &other),
                ("Thesis plain.svg", plain),
                // a formula of another note whose name looks like one of Thesis
                (named_like, &formula_text("z", "Other.md")),
            ],
        );
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Thesis.md"), Path::new("Paper.md"), true).unwrap();
        assert_eq!(fs::read_to_string(v.abs(Path::new("z_media/2026/11/261125_Other formula 1.svg"))).unwrap(), other);
        assert_eq!(fs::read_to_string(v.abs(Path::new("Thesis plain.svg"))).unwrap(), plain);
        assert_eq!(source_of(&v, named_like), "Other.md", "a formula of another note keeps its name and source");
        assert_eq!(text(&v, "Other.md"), "![[261125_Other formula 1.svg]] ![[Thesis plain.svg]] ![[261125_Thesis formula 3.svg]]");
        assert!(v.abs(Path::new("z_media/2026/11/261125_Paper formula 1.svg")).is_file());
        let _ = fs::remove_dir_all(&d);
    }

    // spec: VAULT-049
    #[test]
    fn vault_049_a_file_renamed_by_hand_keeps_its_name_but_its_source_follows() {
        let (mut v, d) = vault_with("v049hand", &[("Thesis.md", "![[my equation.svg]]"), ("my equation.svg", &formula_text("x", "Thesis.md"))]);
        let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Thesis.md"), Path::new("Paper.md"), true).unwrap();
        assert!(v.abs(Path::new("my equation.svg")).is_file());
        assert_eq!(source_of(&v, "my equation.svg"), "Paper.md");
        assert_eq!(text(&v, "Paper.md"), "![[my equation.svg]]");
        assert_eq!(done.formulas, vec![PathBuf::from("my equation.svg")]);
        let _ = fs::remove_dir_all(&d);
    }

    // spec: VAULT-049
    #[test]
    fn vault_049_a_taken_name_gets_the_next_free_number() {
        let (mut v, d) = vault_with(
            "v049clash",
            &[
                ("Thesis.md", "![[261125_Thesis formula 1.svg]]"),
                (SVG1, &formula_text("x", "Thesis.md")),
                // the new name is taken, by a formula of an older Paper note (renamed away since) and by a plain file
                ("z_media/2026/11/261125_Paper formula 1.svg", &formula_text("old", "Gone.md")),
                ("z_media/2026/11/261125_Paper formula 2.svg", "not a formula"),
            ],
        );
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Thesis.md"), Path::new("Paper.md"), true).unwrap();
        assert_eq!(fs::read_to_string(v.abs(Path::new("z_media/2026/11/261125_Paper formula 2.svg"))).unwrap(), "not a formula", "nothing is overwritten");
        assert_eq!(source_of(&v, "z_media/2026/11/261125_Paper formula 1.svg"), "Gone.md");
        assert_eq!(source_of(&v, "z_media/2026/11/261125_Paper formula 3.svg"), "Paper.md");
        assert_eq!(text(&v, "Paper.md"), "![[261125_Paper formula 3.svg]]");
        let _ = fs::remove_dir_all(&d);
    }

    // spec: VAULT-049, VAULT-013
    #[test]
    fn vault_049_with_update_links_off_the_file_keeps_its_name_so_embeds_work_and_source_follows() {
        let (mut v, d) = vault_with("v049off", &[("Thesis.md", "![[261125_Thesis formula 1.svg]]"), (SVG1, &formula_text("x", "Thesis.md"))]);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Thesis.md"), Path::new("Paper.md"), false).unwrap();
        assert!(v.abs(Path::new(SVG1)).is_file());
        assert_eq!(source_of(&v, SVG1), "Paper.md");
        assert_eq!(text(&v, "Paper.md"), "![[261125_Thesis formula 1.svg]]");
        let _ = fs::remove_dir_all(&d);
    }

    // spec: VAULT-049, DATA-009
    #[test]
    fn vault_049_a_formula_that_cannot_follow_is_reported_and_the_rename_stands() {
        let (mut v, d) = vault_with("v049fail", &[("Thesis.md", "![[261125_Thesis formula 1.svg]]"), (SVG1, &formula_text("x", "Thesis.md"))]);
        // another program changed the file after the scan: it names another note now
        let changed = formula_text("x", "Elsewhere.md");
        fs::write(v.abs(Path::new(SVG1)), &changed).unwrap();
        let done = v.rename(crate::git::TreeGuard::shared_test(), Path::new("Thesis.md"), Path::new("Paper.md"), true).unwrap();
        assert!(v.abs(Path::new("Paper.md")).is_file(), "the note was renamed");
        assert_eq!(done.formula_failures.len(), 1, "{:?}", done.formula_failures);
        assert_eq!(done.formula_failures[0].0, PathBuf::from(SVG1));
        assert!(done.formula_failures[0].1.contains("another program"), "{}", done.formula_failures[0].1);
        assert_eq!(fs::read_to_string(v.abs(Path::new(SVG1))).unwrap(), changed, "left as it was");
        assert!(done.formulas.is_empty());
        assert_eq!(text(&v, "Paper.md"), "![[261125_Thesis formula 1.svg]]", "the embed still works");
        let _ = fs::remove_dir_all(&d);
    }

    // spec: VAULT-049
    #[test]
    fn vault_049_a_rename_that_only_changes_the_date_prefix_keeps_the_formula_name() {
        let (mut v, d) = vault_with("v049date", &[("260101_Thesis.md", "![[261125_Thesis formula 1.svg]]"), (SVG1, &formula_text("x", "260101_Thesis.md"))]);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("260101_Thesis.md"), Path::new("270202_Thesis.md"), true).unwrap();
        assert!(v.abs(Path::new(SVG1)).is_file(), "the formula name has no date prefix of the note");
        assert_eq!(source_of(&v, SVG1), "270202_Thesis.md");
        let _ = fs::remove_dir_all(&d);
    }

    // spec: EDIT-183
    #[test]
    fn edit_183_the_vault_reads_types_json_with_every_scan() {
        use crate::properties::PropType;
        let d = test_dir::TestDir::new("vault-types");
        let mut v = Vault::open(&d).unwrap();
        assert_eq!(v.prop_types.get("due"), None, "no file: nothing declared");
        fs::create_dir_all(d.join(".obsidian")).unwrap();
        fs::write(d.join(".obsidian/types.json"), r#"{"types": {"due": "date", "n": "number"}}"#).unwrap();
        v.rescan();
        assert_eq!((v.prop_types.get("due"), v.prop_types.get("N")), (Some(PropType::Date), Some(PropType::Number)));
        fs::write(d.join(".obsidian/types.json"), r#"{"types": {"due": "checkbox"}}"#).unwrap();
        v.rescan();
        assert_eq!((v.prop_types.get("due"), v.prop_types.get("n")), (Some(PropType::Checkbox), None), "the new file replaces the old declarations");
        fs::write(d.join(".obsidian/types.json"), "not json").unwrap();
        v.rescan();
        assert_eq!(v.prop_types.get("due"), None, "a file that is no types.json declares nothing");
        // `.obsidian` is no part of the vault's files
        assert!(v.files.iter().all(|f| !f.rel.starts_with(".obsidian")));
    }

    fn typed(kind: &str, body: &str) -> String {
        format!("---\ntype: {kind}\n---\n{body}")
    }

    fn type_reads() -> usize {
        TYPE_READS.with(std::cell::Cell::get)
    }

    // spec: LINK-067
    #[test]
    fn link_067_the_vault_reads_each_note_once_for_its_type_and_keeps_the_counts_with_the_limits() {
        TYPE_READS.with(|c| c.set(0));
        let (v, _d) = vault_with("types-scan", &[("A.md", &typed("recipe", "# A\n")), ("B.md", &typed("\"Recipe\"", "# B\n")), ("C.md", &typed("trip", "# C\n")), ("D.md", "# D\n"), ("E.md", &typed(&"x".repeat(65), "# E\n"))]);
        assert_eq!(type_reads(), 5, "the scan read the type of each note once and made no other pass");
        assert_eq!(v.type_values(), vec![("recipe".to_string(), 2), ("trip".to_string(), 1)], "counted, lower case, a value of more than 64 characters left out");
        assert!(v.types_epoch() > 0, "the values that came moved the epoch");
        let (n, _) = vault_with("types-asking", &[]);
        assert_eq!((n.types_epoch(), n.type_values()), (0, vec![]), "a vault without notes has no values and an epoch that never moved");
        let epoch = v.types_epoch();
        assert_eq!(v.type_values().len() + v.type_values().len(), 4, "asking for the values twice");
        assert_eq!((type_reads(), v.types_epoch()), (5, epoch), "asking reads no note");
    }

    // spec: LINK-067
    #[test]
    fn link_067_a_save_that_leaves_the_type_alone_moves_no_epoch_and_reads_one_note_at_most() {
        let body = "# A\nprose line\n";
        let (mut v, _d) = vault_with("types-same", &[("A.md", &typed("recipe", body)), ("B.md", &typed("recipe", "# B\n")), ("C.md", "# C\n")]);
        let (rel, epoch, counts) = (Path::new("A.md"), v.types_epoch(), v.type_values());
        TYPE_READS.with(|c| c.set(0));
        v.set_note_text(rel, &typed("recipe", "# A\nprose xline\n"));
        assert_eq!((type_reads(), v.types_epoch()), (0, epoch), "a key typed into prose reads no front matter");
        v.set_note_text(rel, &typed("recipe", "# A\nprose xline [[B]]\n"));
        assert_eq!((type_reads(), v.types_epoch()), (1, epoch), "a link typed reads this one note, of 3, and the epoch stays");
        v.set_note_text(rel, &typed("recipe", "# A\nprose xline [[B]]\n"));
        assert_eq!(type_reads(), 1, "a save of the same text reads nothing");
        v.index_written(Path::new("C.md"), "# C\nsee [[A]]\n");
        assert_eq!((type_reads(), v.types_epoch(), v.type_values()), (2, epoch, counts), "a note without a type that is saved reads itself only");
    }

    // spec: LINK-067
    #[test]
    fn link_067_a_save_that_changes_the_type_updates_the_counts_and_moves_the_epoch_once() {
        let (mut v, _d) = vault_with("types-change", &[("A.md", &typed("recipe", "# A\n")), ("B.md", &typed("recipe", "# B\n")), ("C.md", "# C\n")]);
        let rel = Path::new("A.md");
        let epoch = v.types_epoch();
        TYPE_READS.with(|c| c.set(0));
        v.set_note_text(rel, &typed("trip", "# A\n"));
        assert_eq!((v.types_epoch(), type_reads()), (epoch + 1, 1), "one change, one move, one note read");
        assert_eq!(v.type_values(), vec![("recipe".to_string(), 1), ("trip".to_string(), 1)]);
        v.set_note_text(Path::new("C.md"), &typed("trip", "# C\n"));
        assert_eq!((v.types_epoch(), v.type_values()), (epoch + 2, vec![("recipe".to_string(), 1), ("trip".to_string(), 2)]), "a note that gets a type");
        v.set_note_text(rel, "# A\n");
        assert_eq!((v.types_epoch(), v.type_values()), (epoch + 3, vec![("recipe".to_string(), 1), ("trip".to_string(), 1)]), "a note that loses its type");
        v.set_note_text(Path::new("B.md"), "# B\n");
        assert_eq!(v.type_values(), vec![("trip".to_string(), 1)], "a value no note has any more is gone");
    }

    // spec: LINK-067
    #[test]
    fn link_067_a_rename_and_a_delete_move_the_counts_with_the_note() {
        let (mut v, _d) = vault_with("types-files", &[("A.md", &typed("recipe", "# A\n")), ("B.md", &typed("trip", "# B\n")), ("C.md", "# C\n")]);
        let epoch = v.types_epoch();
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("C.md"), Path::new("D.md"), true).unwrap();
        assert_eq!(v.types_epoch(), epoch, "a note without a type that is renamed changes no value");
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("A.md"), Path::new("Z.md"), true).unwrap();
        assert_eq!(v.type_values(), vec![("recipe".to_string(), 1), ("trip".to_string(), 1)], "the value stays with the renamed note");
        assert_eq!(v.type_value_of(Path::new("Z.md")).as_deref(), Some("recipe"));
        let epoch = v.types_epoch();
        v.trash(crate::git::TreeGuard::shared_test(), Path::new("Z.md")).unwrap();
        assert_eq!(v.type_values(), vec![("trip".to_string(), 1)], "a deleted note takes its value off");
        assert!(v.types_epoch() > epoch);
        let epoch = v.types_epoch();
        v.trash(crate::git::TreeGuard::shared_test(), Path::new("D.md")).unwrap();
        assert_eq!(v.types_epoch(), epoch, "a deleted note without a type moves nothing");
    }

    // spec: SYNC-149, SEC-047
    #[test]
    fn sync_149_the_export_writers_refuse_a_place_that_does_not_fit_the_vault_and_the_lock_of_another_vault() {
        let d = temp_vault("sync-149-export");
        let elsewhere = temp_vault("sync-149-export-elsewhere");
        let inside = d.join("exports").join("a.pdf");
        let outside = elsewhere.join("b.pdf");
        assert!(ExportPlace::lies_in(&d, &inside) && !ExportPlace::lies_in(&d, &outside) && !ExportPlace::lies_in(Path::new(""), &inside));
        // a file in the vault with no guard is no place; a place outside needs none
        assert!(ExportPlace::of(&d, &inside, None).is_err());
        assert!(matches!(ExportPlace::of(&d, &outside, None), Ok(ExportPlace::Outside(_))));
        // the break: take the check of `inside` out of `write_export`, so `Outside` is written for a path in the vault
        let e = write_export(&d, ExportPlace::Outside(&inside), b"pdf").unwrap_err();
        assert!(e.to_string().contains("whose files are not held"), "{e}");
        assert!(!d.join("exports").exists(), "no folder was made");
        // the guard of another vault is no proof for this one
        let tree = crate::git::TreeLock::for_vault(&elsewhere).hold();
        assert!(write_export_new(&d, ExportPlace::InVault(&tree, &inside), b"pdf").is_err());
        assert!(!d.join("exports").exists());
        // the guard of this vault writes
        let own = crate::git::TreeLock::for_vault(&d).hold();
        write_export(&d, ExportPlace::InVault(&own, &inside), b"pdf").unwrap();
        assert_eq!(fs::read(&inside).unwrap(), b"pdf");
        // a guard for a path outside the vault is refused too
        assert!(write_export(&d, ExportPlace::InVault(&own, &outside), b"pdf").is_err());
        assert!(!outside.exists());
    }

    // spec: DATA-016
    #[test]
    fn data_016_an_export_name_is_numbered_and_the_write_never_replaces() {
        let d = test_dir::TestDir::new("free-export-path");
        let file = d.join("exports").join("Plan.pdf");
        assert_eq!(numbered_export_path(&file, 1), file);
        assert_eq!(numbered_export_path(&file, 3), d.join("exports").join("Plan (3).pdf"));
        assert_eq!(numbered_export_path(&d.join("Plan"), 2), d.join("Plan (2)"));
        let tree = crate::git::TreeLock::for_vault(&d).hold();
        write_export_new(&d, ExportPlace::InVault(&tree, &file), b"one").unwrap();
        // the write itself refuses: the file is as it was
        let e = write_export_new(&d, ExportPlace::InVault(&tree, &file), b"two").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fsutil::read(&file).unwrap(), b"one");
    }
}

#[cfg(test)]
#[path = "vault_read_failed_tests.rs"]
mod read_failed_tests;

#[cfg(test)]
#[path = "vault_exact_names_tests.rs"]
mod exact_names_tests;
