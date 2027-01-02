//! A text file as it is edited (EDIT-315): the buffer, and how it is turned back into the bytes of the file. The buffer holds
//! the text with line feeds only and without the byte order mark; the file's character set, its line ends line by line and its mark
//! are remembered and put back when it is written, so a save writes the file as it was found plus what was typed, and nothing else.

use super::file;
use crate::encoding::Charset;
use crate::i18n::tr_args;
use crate::scheduler::Retry;
use crate::vault::Stamp;
use std::io::Read;
use std::path::Path;
use std::time::Instant;

/// The UTF-8 byte order mark.
const BOM: &str = "\u{feff}";

/// A kind of line end (EDIT-315): Unix, Windows, or classic Mac (a lone carriage return).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eol {
    Lf,
    Crlf,
    Cr,
}

impl Eol {
    /// The characters of the end.
    pub fn chars(self) -> &'static str {
        match self {
            Eol::Lf => "\n",
            Eol::Crlf => "\r\n",
            Eol::Cr => "\r",
        }
    }

    /// The short name: “LF”, “CRLF”, “CR”.
    pub fn name(self) -> &'static str {
        match self {
            Eol::Lf => "LF",
            Eol::Crlf => "CRLF",
            Eol::Cr => "CR",
        }
    }

    /// The words for the kind: “Windows line endings (CRLF)”.
    pub fn words(self) -> &'static str {
        match self {
            Eol::Lf => "Unix line endings (LF)",
            Eol::Crlf => "Windows line endings (CRLF)",
            Eol::Cr => "classic Mac line endings (CR)",
        }
    }
}

/// The line end new lines get on this system; CR is the system's on none.
pub const NATIVE: Eol = if cfg!(windows) { Eol::Crlf } else { Eol::Lf };

/// The bytes of the file `abs`, at most one more than an edited file may have.
pub fn read_bytes(abs: &Path) -> Result<Vec<u8>, String> {
    let file = crate::fsutil::open_read(abs).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(file::MAX_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// Do the bytes say clearly that they are not in the set `set` (EDIT-340)? A byte order mark of another set; UTF-8 with characters
/// outside ASCII when the set is another one; and for UTF-16 a text without any NUL byte.
fn speaks_against(bytes: &[u8], set: Charset) -> bool {
    let mark = match bytes {
        [0xef, 0xbb, 0xbf, ..] => Some(Charset::Utf8),
        [0xff, 0xfe, ..] => Some(Charset::Utf16Le),
        [0xfe, 0xff, ..] => Some(Charset::Utf16Be),
        _ => None,
    };
    if let Some(mark) = mark {
        return mark != set;
    }
    let utf8_words = !bytes.is_ascii() && std::str::from_utf8(bytes).is_ok();
    if matches!(set, Charset::Utf16Le | Charset::Utf16Be) {
        return !bytes.is_empty() && (utf8_words || !bytes.contains(&0));
    }
    set != Charset::Utf8 && utf8_words
}

/// The open buffer of a text file that can be edited.
pub struct TextDoc {
    /// the text being edited: line feeds only, no byte order mark
    pub text: String,
    /// the character set the file is read and written in
    pub charset: Charset,
    /// the file starts with a byte order mark (UTF-8 or UTF-16): it is written back
    bom: bool,
    /// the character set was found by the detector, not chosen by the person
    pub detected: bool,
    /// the text as last read or written, and the line end the file had at each of its lines that end
    orig: String,
    orig_ends: Vec<Eol>,
    /// the most common line end of the file: new and changed lines get it
    common: Eol,
    /// the person chose to convert: every line gets this end at the next save
    pub convert: Option<Eol>,
    /// the size of the file when it was read or written
    bytes: usize,
    pub dirty: bool,
    pub last_edit: Instant,
    /// What the file held when this buffer was loaded or last saved; a different content on disk at save time is a conflict (DATA-003).
    pub base: Stamp,
    /// why the last save failed; the buffer stays dirty (DATA-009)
    pub save_error: Option<String>,
    /// the first character the file's character set cannot hold, and its line (counted from 1): the save is stopped
    pub blocked: Option<(char, usize)>,
    pub retry: Retry,
    /// the character set the file had before Save as UTF-8 or Convert to UTF-8 changed it: the save that writes the new one puts the bytes on disk
    /// in the trash first (EDIT-315, DATA-008); `None` for a file that was UTF-8 already
    pub was: Option<Charset>,
    /// the file as it was read is in the history (or the history is off): the first save does not keep it again (EDIT-315)
    pub original_kept: bool,
    /// The buffer took this version from a file another program wrote, and no save has marked the file for it yet (DATA-047).
    pub outside: bool,
    /// the set remembered for the file does not fit its bytes (EDIT-340): the text is shown as detected and nothing is written
    /// until the person chose
    pub unused: Option<Charset>,
}

/// A buffer as it is written: the bytes, and the end of each line of the text.
pub struct Rendered {
    pub bytes: Vec<u8>,
    ends: Vec<Eol>,
}

impl TextDoc {
    /// The buffer of the file `abs` read in the character set that fits it, or the reason it is read-only (EDIT-315). `remembered`
    /// is the set chosen for the file before, `chosen_for` what the file held when the person chose it in this session (EDIT-340).
    pub fn open(abs: &Path, remembered: Option<Charset>, chosen_for: Option<Stamp>) -> Result<TextDoc, String> {
        TextDoc::parse_remembered(&read_bytes(abs)?, remembered, chosen_for)
    }

    /// [`TextDoc::parse`] with a remembered set: used when the person chose it for exactly these bytes, or when the bytes decode
    /// with it and nothing speaks against it; else the file is read as detected and the buffer says so ([`TextDoc::unused`]).
    pub fn parse_remembered(bytes: &[u8], remembered: Option<Charset>, chosen_for: Option<Stamp>) -> Result<TextDoc, String> {
        let Some(set) = remembered else { return TextDoc::parse(bytes, None) };
        if chosen_for == Some(Stamp::of_bytes(bytes)) {
            return TextDoc::parse(bytes, Some(set));
        }
        if !speaks_against(bytes, set) {
            if let Ok(doc) = TextDoc::parse(bytes, Some(set)) {
                return Ok(doc);
            }
        }
        let mut doc = TextDoc::parse(bytes, None).map_err(|why| tr_args("text-charset-unused-why", &[("remembered", set.name()), ("why", why.as_str())]))?;
        doc.unused = Some(set);
        Ok(doc)
    }

    /// The text of `bytes`, its character set and whether it has a byte order mark. `force` reads the file in that set instead of the
    /// one the detector finds.
    fn decode(bytes: &[u8], force: Option<Charset>) -> Result<(String, Charset, bool), String> {
        let binary = || "it is binary (NUL bytes) or UTF-32".to_string();
        let set = match force {
            Some(set) => set,
            None => {
                let found = Charset::detect(bytes).ok_or_else(binary)?;
                // a few bad bytes in a UTF-8 text are damage, not Windows-1252: the umlauts would show as “Ã¤” (DATA-008)
                match Charset::damaged_utf8(bytes).filter(|_| found.is_single_byte()) {
                    Some(at) => return Err(format!("damaged UTF-8 (byte {at})")),
                    None => found,
                }
            }
        };
        let utf16 = matches!(set, Charset::Utf16Le | Charset::Utf16Be);
        if force.is_some() && !utf16 && bytes[..bytes.len().min(file::SNIFF_BYTES)].contains(&0) {
            return Err(binary());
        }
        let mark: &[u8] = match set {
            Charset::Utf8 => &[0xef, 0xbb, 0xbf],
            Charset::Utf16Le => &[0xff, 0xfe],
            Charset::Utf16Be => &[0xfe, 0xff],
            _ => &[],
        };
        let (body, bom) = match bytes.strip_prefix(mark) {
            Some(body) if !mark.is_empty() => (body, true),
            _ => (bytes, false),
        };
        let text = match set {
            Charset::Utf8 => std::str::from_utf8(body).map(str::to_string).map_err(|_| "it is not UTF-8".to_string())?,
            Charset::Utf16Le | Charset::Utf16Be => Charset::decode_utf16(body, set == Charset::Utf16Le).ok_or_else(|| "it is not valid UTF-16".to_string())?,
            single => single.decode_single(bytes),
        };
        Ok((text, set, bom))
    }

    /// The buffer of a file that holds `bytes` (see [`TextDoc::open`]).
    pub fn parse(bytes: &[u8], force: Option<Charset>) -> Result<TextDoc, String> {
        if bytes.len() > file::MAX_BYTES {
            return Err("it is over 2 MiB".into());
        }
        let (read, charset, bom) = TextDoc::decode(bytes, force)?;
        let (text, orig_ends) = split_ends(&read);
        // what is shown must be what is saved: the check comes after the decoding (SEC-069)
        if text.chars().any(file::is_inert_char) {
            return Err("it has control or invisible characters".into());
        }
        let common = most_common(&orig_ends);
        Ok(TextDoc {
            orig: text.clone(),
            text,
            charset,
            bom,
            detected: force.is_none(),
            orig_ends,
            common,
            convert: None,
            bytes: bytes.len(),
            dirty: false,
            last_edit: crate::scheduler::now(),
            base: Stamp::of_bytes(bytes),
            save_error: None,
            blocked: None,
            retry: Retry::default(),
            was: None,
            original_kept: false,
            outside: false,
            unused: None,
        })
    }

    /// The end each line of the text is written with: a line that is still as it was keeps its end (the lines are matched from the
    /// start and from the end of the file), a new or changed one gets the most common end, a conversion sets all.
    fn line_ends(&self) -> Vec<Eol> {
        let new: Vec<&str> = self.text.split_inclusive('\n').collect();
        if let Some(all) = self.convert {
            return vec![all; new.len()];
        }
        let old: Vec<&str> = self.orig.split_inclusive('\n').collect();
        let start = new.iter().zip(&old).take_while(|(a, b)| a == b).count();
        let end = new[start..].iter().rev().zip(old[start..].iter().rev()).take_while(|(a, b)| a == b).count();
        let kept = |old_line: usize| self.orig_ends.get(old_line).copied().unwrap_or(self.common);
        (0..new.len())
            .map(|i| {
                if i < start {
                    kept(i)
                } else if i >= new.len() - end {
                    kept(old.len() - (new.len() - i))
                } else {
                    self.common
                }
            })
            .collect()
    }

    /// The text as it is written before it is encoded: the lines with their own ends, and the end of each line.
    fn wire(&self) -> (String, Vec<Eol>) {
        let ends = self.line_ends();
        let mut wire = String::with_capacity(self.text.len() + ends.len());
        for (line, end) in self.text.split_inclusive('\n').zip(&ends) {
            match line.strip_suffix('\n') {
                Some(body) => {
                    wire.push_str(body);
                    wire.push_str(end.chars());
                }
                None => wire.push_str(line),
            }
        }
        (wire, ends)
    }

    /// The buffer as the file's bytes, or the first character the character set cannot hold with its line (counted from 1).
    pub fn render(&self) -> Result<Rendered, (char, usize)> {
        let (wire, ends) = self.wire();
        let bytes = match self.charset {
            Charset::Utf8 if self.bom => format!("{BOM}{wire}").into_bytes(),
            Charset::Utf8 => wire.into_bytes(),
            Charset::Utf16Le => Charset::encode_utf16(&wire, true, self.bom),
            Charset::Utf16Be => Charset::encode_utf16(&wire, false, self.bom),
            set => set.encode_single(&wire).map_err(|c| (c, wire[..wire.find(c).unwrap_or(0)].matches('\n').count() + 1))?,
        };
        Ok(Rendered { bytes, ends })
    }

    /// What goes to the recovery folder at exit (DATA-011): the file as it would be written, and when its character set cannot hold the text,
    /// the same text with its line ends as UTF-8, so that a buffer that could not be saved is never left out.
    pub fn rescue_bytes(&self) -> Vec<u8> {
        self.render().map_or_else(|_| self.wire().0.into_bytes(), |r| r.bytes)
    }

    /// The file was written as `rendered` and holds `stamp` now: this is what the lines are matched with from here on.
    pub fn settle(&mut self, rendered: &Rendered, stamp: Stamp) {
        let terminated = self.text.matches('\n').count();
        self.orig = self.text.clone();
        self.orig_ends = rendered.ends.iter().take(terminated).copied().collect();
        self.common = most_common(&self.orig_ends);
        self.convert = None;
        self.bytes = rendered.bytes.len();
        (self.base, self.dirty, self.save_error, self.blocked, self.was) = (stamp, false, None, None, None);
        self.retry.clear();
    }

    /// Write the file in UTF-8 from now on (the offer after a character the set cannot hold): the next save writes it so.
    pub fn use_utf8(&mut self) {
        if self.unused.is_some() {
            return;
        }
        if self.charset != Charset::Utf8 {
            self.was = Some(self.charset);
        }
        (self.charset, self.bom, self.detected, self.blocked, self.save_error) = (Charset::Utf8, false, false, None, None);
        self.dirty = true;
        self.last_edit = crate::scheduler::now();
    }

    /// Convert the line ends of the whole file at the next save, which makes the file edited.
    pub fn convert_to(&mut self, end: Eol) {
        if self.unused.is_some() {
            return;
        }
        self.convert = Some(end);
        self.dirty = true;
        self.last_edit = crate::scheduler::now();
    }

    /// How many bytes the file has.
    pub fn file_len(&self) -> usize {
        self.bytes
    }

    /// The lines of the buffer (an empty last line after a final line feed is no line).
    pub fn line_count(&self) -> usize {
        self.text.split_inclusive('\n').count()
    }

    fn count(&self, end: Eol) -> usize {
        self.orig_ends.iter().filter(|e| **e == end).count()
    }

    /// The line ends the file has: “LF”, “CRLF”, “CR (classic Mac)” or “mixed line ends”; a file without a line end has the system's.
    pub fn eol_words(&self) -> String {
        if let Some(end) = self.convert {
            return format!("{} (converted)", end.name());
        }
        let kinds: Vec<Eol> = [Eol::Lf, Eol::Crlf, Eol::Cr].into_iter().filter(|e| self.count(*e) > 0).collect();
        match kinds[..] {
            [] => NATIVE.name().to_string(),
            [Eol::Cr] => "CR (classic Mac)".to_string(),
            [one] => one.name().to_string(),
            _ => "mixed line ends".to_string(),
        }
    }

    /// The kinds of line end the file has that are not the system's.
    fn foreign(&self) -> Vec<Eol> {
        [Eol::Lf, Eol::Crlf, Eol::Cr].into_iter().filter(|e| *e != NATIVE && self.count(*e) > 0).collect()
    }

    /// Is a line end of the file not the system's own, so that the tab asks whether to convert (CR is the system's on none)? The answer
    /// is the end to convert to.
    pub fn convert_offer(&self) -> Option<Eol> {
        (self.convert.is_none() && !self.foreign().is_empty()).then_some(NATIVE)
    }

    /// What the question names: the one kind of foreign end the file has, or `None` for several (a mixed file).
    pub fn foreign_kind(&self) -> Option<Eol> {
        match self.foreign()[..] {
            [one] => Some(one),
            _ => None,
        }
    }
}

/// The text with line feeds only, and the end each of its lines had: LF, CRLF, or a lone CR (classic Mac); an unended last line has none.
fn split_ends(read: &str) -> (String, Vec<Eol>) {
    let (mut text, mut ends) = (String::with_capacity(read.len()), Vec::new());
    let mut chars = read.chars().peekable();
    while let Some(c) = chars.next() {
        let end = match c {
            '\n' => Eol::Lf,
            '\r' if chars.peek() == Some(&'\n') => {
                chars.next();
                Eol::Crlf
            }
            '\r' => Eol::Cr,
            c => {
                text.push(c);
                continue;
            }
        };
        text.push('\n');
        ends.push(end);
    }
    (text, ends)
}

/// The kind of end that most lines have; a tie, and a file with no line end, take the system's own.
fn most_common(ends: &[Eol]) -> Eol {
    let count = |e: Eol| ends.iter().filter(|x| **x == e).count();
    [Eol::Lf, Eol::Crlf, Eol::Cr].into_iter().fold(NATIVE, |best, e| if count(e) > count(best) { e } else { best })
}
