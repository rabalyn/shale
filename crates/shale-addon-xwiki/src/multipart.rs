//! The body of a `multipart/form-data` upload (XWIKI-175, #1412): one file in the field `upload`, as the browser's file uploader of the XWiki sends it. Pure
//! text and bytes: the file is written and sent by [`crate::files`] and [`crate::client`]. The boundary is **proven absent** from the file and from its name, so
//! no content can end the part early; the file name is written the way a browser writes it (UTF-8, the quote, the carriage return and the line feed as
//! `%22`, `%0D`, `%0A`), so no name can leave its quotes or add a header.

use sha2::{Digest, Sha256};

/// The name of the form field the XWiki's file uploader reads (`FileUploader`).
pub const FIELD: &str = "upload";

/// What the body is larger than the file by, at most: the boundary lines, the two headers and the file name (a name is at most 250 characters, each at most
/// four bytes, each at most three bytes as `%XX`). The limit of a file that is sent this way is the limit of XWIKI-013 less this (XWIKI-175).
pub const SLACK: u64 = 4096;

/// A file name as the quoted `filename="…"` of a part: a quote, a control character and a line break are percent-encoded as a browser does (WHATWG, the
/// `multipart/form-data` encoding), everything else is the UTF-8 of the name as it is. (The names of the add-on hold none of them: `attachment_name`
/// leaves them out; this is the second line of defence.)
pub fn quoted_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c == '"' || c.is_control() {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether `needle` is in `hay`.
fn contains(hay: &[u8], needle: &[u8]) -> bool {
    let Some(&first) = needle.first() else { return true };
    let mut from = 0;
    while let Some(at) = hay[from..].iter().position(|b| *b == first) {
        let start = from + at;
        if hay[start..].starts_with(needle) {
            return true;
        }
        from = start + 1;
    }
    false
}

/// The boundary of round `round` for `seed` (a clock, so two runs differ) and `name`: 128 bits of a SHA-256, so no text has it by chance.
pub fn candidate(seed: u64, round: u64, name: &str) -> String {
    let digest = Sha256::new().chain_update(seed.to_le_bytes()).chain_update(round.to_le_bytes()).chain_update(name.as_bytes()).finalize();
    let hex: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("----ShaleXWiki{hex}")
}

/// A boundary that is in neither the file's bytes nor its name: the first candidate (round 0, 1, 2 …) that does not occur. It is checked, not hoped for: the loop
/// ends only with a boundary that is absent, whatever the file holds.
pub fn boundary(name: &str, content: &[u8], seed: u64) -> String {
    let mut round: u64 = 0;
    loop {
        let candidate = candidate(seed, round, name);
        if !contains(content, candidate.as_bytes()) && !name.contains(&candidate) {
            return candidate;
        }
        round += 1;
    }
}

/// The body: the one part with the file, then the closing line. `boundary` must be one that [`boundary`] made for this content and name.
pub fn body(boundary: &str, name: &str, content: &[u8]) -> Vec<u8> {
    let head = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{FIELD}\"; filename=\"{}\"\r\nContent-Type: application/octet-stream\r\n\r\n", quoted_name(name));
    let tail = format!("\r\n--{boundary}--\r\n");
    let mut out = Vec::with_capacity(head.len() + content.len() + tail.len());
    out.extend_from_slice(head.as_bytes());
    out.extend_from_slice(content);
    out.extend_from_slice(tail.as_bytes());
    out
}
