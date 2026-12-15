//! The legacy fingerprint of the owned parts (EXT-098, ZAM-039, OWN-015): the host writes the first 32 hex digits of the SHA-256 of the
//! owned text of the finished note **without the person's blocks**, so that an older Shale, which counts them in the section, sees a hash that does not
//! match and keeps its own copy before it writes. A newer Shale reads it as the proof that a note nobody edited since is unedited (OWN-017). The text is
//! built exactly as `Existing::owned_text` of today's `zammad/note.rs` does.

use super::parse::Existing;
use super::LayoutExt;
use shale_source_protocol::NoteLayout;

/// The first 32 hex digits of the SHA-256 of an owned text.
pub fn fingerprint(owned: &str) -> String {
    let h = crate::digest::sha256_hex(owned.as_bytes());
    h[..32].to_string()
}

/// The owned parts as one text, for the fingerprint: the owned entries of the front matter without the hash itself, the
/// title, the lines under it and the owned sections, each followed by a newline. A list with a prefix counts with its
/// owned entries only.
pub fn owned_text(layout: &NoteLayout, e: &Existing) -> String {
    let mut out = String::new();
    for en in &e.front {
        if layout.is_hash(&en.key) || !layout.owns(&en.key) {
            continue;
        }
        match layout.prefix_of(&en.key) {
            Some(prefix) => out.push_str(&format!("{}: {}\n", en.key, e.prefixed(&en.key, prefix).join(","))),
            None => {
                out.push_str(&en.lines.join("\n"));
                out.push('\n');
            }
        }
    }
    out.push_str(&e.title);
    out.push('\n');
    out.push_str(&e.intro.join("\n"));
    out.push('\n');
    for s in &e.sections {
        out.push_str(&s.text);
        out.push('\n');
    }
    out
}
