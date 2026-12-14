//! A text file as it is edited (EDIT-308): the buffer, and how it is turned back into the bytes of the file. The buffer holds
//! the text with line feeds only and without the byte order mark; the file's own line ends and mark are remembered and put back
//! when it is written, so a save writes the file as it was found plus what was typed, and nothing else.

use super::file;
use crate::scheduler::Retry;
use crate::vault::Stamp;
use std::io::Read;
use std::path::Path;
use std::time::Instant;

/// The UTF-8 byte order mark.
const BOM: &str = "\u{feff}";

/// The open buffer of a text file that can be edited.
pub struct TextDoc {
    /// the text being edited: line feeds only, no byte order mark
    pub text: String,
    /// the file has CRLF line ends (all of them): they are written back
    crlf: bool,
    /// the file starts with a UTF-8 byte order mark: it is written back
    bom: bool,
    pub dirty: bool,
    pub last_edit: Instant,
    /// What the file held when this buffer was loaded or last saved; a different content on disk at save time is a conflict (DATA-003).
    pub base: Stamp,
    /// why the last save failed; the buffer stays dirty (DATA-009)
    pub save_error: Option<String>,
    pub retry: Retry,
}

impl TextDoc {
    /// The buffer of the file `abs`, or the reason it is read-only (EDIT-308): over the limit, UTF-16, not UTF-8, mixed or lone
    /// line ends, or characters that are not shown as they are (SEC-069).
    pub fn open(abs: &Path) -> Result<TextDoc, String> {
        let file = crate::fsutil::open_read(abs).map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        file.take(file::MAX_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        TextDoc::parse(&bytes)
    }

    /// The buffer of a file that holds `bytes` (see [`TextDoc::open`]).
    pub fn parse(bytes: &[u8]) -> Result<TextDoc, String> {
        if bytes.len() > file::MAX_BYTES {
            return Err("it is over 2 MiB".into());
        }
        if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
            return Err("it is UTF-16".into());
        }
        let body = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
        let text = std::str::from_utf8(body).map_err(|_| "it is not UTF-8".to_string())?;
        let (crlf_ends, line_feeds) = (text.matches("\r\n").count(), text.matches('\n').count());
        if crlf_ends > 0 && line_feeds > crlf_ends {
            return Err("its line ends are mixed".into());
        }
        let text = if crlf_ends > 0 { text.replace("\r\n", "\n") } else { text.to_string() };
        if text.chars().any(file::is_inert_char) {
            return Err("it has control or invisible characters".into());
        }
        Ok(TextDoc { text, crlf: crlf_ends > 0, bom: body.len() != bytes.len(), dirty: false, last_edit: Instant::now(), base: Stamp::of_bytes(bytes), save_error: None, retry: Retry::default() })
    }

    /// The file as it is written: the buffer with the file's own line ends and byte order mark.
    pub fn file_text(&self) -> String {
        let mut out = String::with_capacity(self.text.len() + 3);
        if self.bom {
            out.push_str(BOM);
        }
        if self.crlf {
            out.push_str(&self.text.replace('\n', "\r\n"));
        } else {
            out.push_str(&self.text);
        }
        out
    }

    /// The lines of the buffer (an empty last line after a final line feed is no line).
    pub fn line_count(&self) -> usize {
        self.text.split_inclusive('\n').count()
    }
}

impl TextDoc {
    /// How many bytes the file has when it is written.
    pub fn file_len(&self) -> usize {
        self.text.len() + if self.bom { BOM.len() } else { 0 } + if self.crlf { self.text.matches('\n').count() } else { 0 }
    }
}
