//! A text file as it is read to be shown (VAULT-062, EDIT-204, SEC-069): the content check, the size limit, and
//! the text made inert. One read for the tab, the reading view, the editor and the exports; the reads are kept
//! for a moment ([`cached`]), so a frame does not go to the disk.

use crate::encoding::Charset;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// How much of a file is read and shown; a longer one shows its start with a note (EDIT-204).
pub const MAX_BYTES: usize = crate::limits::MAX_TEXT_FILE_BYTES;
/// How much of the start of a file the content check looks at (VAULT-062).
pub const SNIFF_BYTES: usize = 8 << 10;
/// A file is looked at again after this long.
const RECHECK: Duration = Duration::from_secs(1);
/// Files kept; the cache starts over when it is full.
const CACHE_MAX: usize = 64;

/// What reading a file gave.
#[derive(Debug, PartialEq)]
pub enum Loaded {
    Text(TextFile),
    /// not text (VAULT-062): binary (a NUL byte in the start), UTF-32, or UTF-16 that is not valid
    NotText,
    Unreadable(String),
}

/// The text of a file, as it is shown: inert (SEC-069) and, for a file over the limit, only its start.
#[derive(Debug, PartialEq)]
pub struct TextFile {
    pub text: String,
    /// the byte where each line of `text` starts (an empty last line after a final newline is no line)
    starts: Vec<usize>,
    /// the size of the file on disk
    pub bytes: u64,
    /// the file is longer than the limit: `text` is its start (EDIT-204)
    pub truncated: bool,
}

impl TextFile {
    /// The text of a file of `bytes` bytes on disk, made inert; `truncated` when it is only the start.
    pub fn new(text: &str, bytes: u64, truncated: bool) -> TextFile {
        let text = inert(text);
        let mut starts = Vec::new();
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            starts.push(at);
            at += line.len();
        }
        TextFile { text, starts, bytes, truncated }
    }

    pub fn line_count(&self) -> usize {
        self.starts.len()
    }

    /// Line `n` (counted from 0) without its line end; empty past the last.
    pub fn line(&self, n: usize) -> &str {
        self.lines(n, n)
    }

    /// Lines `first` to `last` (counted from 0, both included, clamped) as one text without the last line end.
    pub fn lines(&self, first: usize, last: usize) -> &str {
        let Some(&from) = self.starts.get(first) else { return "" };
        let to = self.starts.get(last + 1).copied().unwrap_or(self.text.len());
        self.text[from..to].strip_suffix('\n').unwrap_or(&self.text[from..to])
    }

    /// The byte where line `n` starts (the end of the text past the last line).
    pub fn start_of(&self, n: usize) -> usize {
        self.starts.get(n).copied().unwrap_or(self.text.len())
    }
}

/// Does [`inert`] replace `c` by U+FFFD: a C1 control, a direction mark or isolate, a zero-width character, the byte order mark,
/// a line or paragraph separator (SEC-069)?
fn is_hidden(c: char) -> bool {
    matches!(c, '\u{80}'..='\u{9f}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}')
}

/// Would [`inert`] show `c` as something else than itself, apart from the line end and the tab (which the editor shows as they are)?
/// A file with such a character is not edited: what is shown would not be what is saved (EDIT-315).
pub fn is_inert_char(c: char) -> bool {
    c != '\n' && c != '\t' && ((c as u32) < 0x20 || c == '\u{7f}' || is_hidden(c))
}

/// `text` with everything that could do harm or confuse taken out (SEC-069): a control character becomes its
/// picture (`␛`), a character that changes the direction or hides itself becomes U+FFFD, a tab four spaces and
/// a carriage return before a line feed nothing. What is left is shown as it is, never as markdown or HTML.
pub fn inert(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\n' => out.push('\n'),
            '\r' if chars.peek() == Some(&'\n') => {}
            '\t' => out.push_str("    "),
            '\u{7f}' => out.push('\u{2421}'),
            c if (c as u32) < 0x20 => out.push(char::from_u32(0x2400 + c as u32).unwrap_or('\u{fffd}')),
            c if is_hidden(c) => out.push('\u{fffd}'),
            c => out.push(c),
        }
    }
    out
}

/// The text of `bytes`, the start of a file of `size` bytes on disk, if it is text (VAULT-062): valid UTF-8 (a mark
/// at the start is dropped), UTF-16 with a mark, or any other bytes read in the single-byte set that fits them (Windows-1252 first, EDIT-315), and no NUL byte in the first [`SNIFF_BYTES`] (UTF-16 has them
/// by its nature). A cut in the middle of a character at the end of a file that was cut is no fault.
pub fn decode(bytes: &[u8], size: u64) -> Loaded {
    let cut = (bytes.len() as u64) < size;
    let utf16 = |le: bool| {
        let mut units: Vec<u16> = bytes[2..].as_chunks::<2>().0.iter().map(|p| if le { u16::from_le_bytes(*p) } else { u16::from_be_bytes(*p) }).collect();
        // (a cut file may end between the two halves of a character)
        if cut && units.last().is_some_and(|u| (0xd800..0xdc00).contains(u)) {
            units.pop();
        }
        let units = units.into_iter();
        // (a mark followed by two zero bytes is UTF-32, which is not read)
        let text: Option<String> = char::decode_utf16(units).collect::<Result<_, _>>().ok().filter(|_| bytes.get(2..4) != Some(&[0u8, 0][..]));
        text.map_or(Loaded::NotText, |t| Loaded::Text(TextFile::new(&t, size, cut)))
    };
    if bytes.starts_with(&[0xff, 0xfe]) {
        return utf16(true);
    }
    if bytes.starts_with(&[0xfe, 0xff]) {
        return utf16(false);
    }
    // UTF-16 without a mark, found by its NUL bytes (EDIT-315)
    if let Some(le @ (Charset::Utf16Le | Charset::Utf16Be)) = Charset::detect(&bytes[..bytes.len().min(SNIFF_BYTES)]) {
        let even = &bytes[..bytes.len() & !1];
        return Charset::decode_utf16(even, le == Charset::Utf16Le).map_or(Loaded::NotText, |t| Loaded::Text(TextFile::new(&t, size, cut)));
    }
    if bytes[..bytes.len().min(SNIFF_BYTES)].contains(&0) {
        return Loaded::NotText;
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(t) => Loaded::Text(TextFile::new(t, size, cut)),
        Err(e) if cut && e.error_len().is_none() => Loaded::Text(TextFile::new(std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or_default(), size, true)),
        // a few bad bytes in a UTF-8 text are damage, not another encoding (DATA-008)
        Err(_) if Charset::damaged_utf8(bytes).is_some() => Loaded::NotText,
        // not UTF-8 and no NUL: Western text of Windows, as browsers read it (VAULT-062)
        Err(_) => Loaded::Text(TextFile::new(&Charset::detect_single(bytes).decode_single(bytes), size, cut)),
    }
}

/// The file `abs` read for showing: at most [`MAX_BYTES`] of it, and when it is longer its start up to the last line
/// end (EDIT-204).
pub fn read(abs: &Path) -> Loaded {
    let file = match crate::fsutil::open_read(abs) {
        Ok(f) => f,
        Err(e) => return Loaded::Unreadable(e.to_string()),
    };
    let size = file.metadata().map_or(0, |m| m.len());
    let mut bytes = Vec::new();
    if let Err(e) = file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes) {
        return Loaded::Unreadable(e.to_string());
    }
    let size = size.max(bytes.len() as u64);
    if bytes.len() > MAX_BYTES {
        bytes.truncate(MAX_BYTES);
        // the start up to the last whole line (a file of one endless line keeps its start)
        if let Some(end) = bytes.iter().rposition(|b| *b == b'\n') {
            bytes.truncate(end + 1);
        }
    }
    decode(&bytes, size)
}

/// Is `abs` a text file (VAULT-062)? Only the start is read.
pub fn is_text(abs: &Path) -> bool {
    let Ok(file) = crate::fsutil::open_read(abs) else { return false };
    let size = file.metadata().map_or(0, |m| m.len());
    let mut head = Vec::new();
    if file.take(SNIFF_BYTES as u64 + 4).read_to_end(&mut head).is_err() {
        return false;
    }
    // (a text longer than what was read may be cut in the middle of a character)
    matches!(decode(&head, size), Loaded::Text(_))
}

type Entry = (Instant, (Option<SystemTime>, u64), Arc<Loaded>);

fn cache() -> &'static Mutex<HashMap<PathBuf, Entry>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Entry>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// The file `abs` as [`read`] gives it, kept for the frames that follow: the disk is asked for the size and the time
/// at most once a second, and the file is read again when they changed.
pub fn cached(abs: &Path) -> Arc<Loaded> {
    cached_at(abs, Instant::now())
}

/// [`cached`] at the time `now`.
pub fn cached_at(abs: &Path, now: Instant) -> Arc<Loaded> {
    let mut map = cache().lock().unwrap_or_else(|e| e.into_inner());
    if let Some((checked, stamp, loaded)) = map.get_mut(abs) {
        if now.saturating_duration_since(*checked) < RECHECK {
            return loaded.clone();
        }
        *checked = now;
        let meta = std::fs::metadata(abs).ok();
        if meta.as_ref().map(|m| (m.modified().ok(), m.len())) == Some(*stamp) {
            return loaded.clone();
        }
    }
    let meta = std::fs::metadata(abs).ok();
    let stamp = meta.map_or((None, 0), |m| (m.modified().ok(), m.len()));
    let loaded = Arc::new(read(abs));
    if map.len() >= CACHE_MAX {
        map.clear();
    }
    map.insert(abs.to_path_buf(), (now, stamp, loaded.clone()));
    loaded
}
