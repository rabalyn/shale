//! The fingerprint of the owned parts (EXT-098, ZAM-039): the host writes the first 32 hex digits of the SHA-256 of the
//! owned text of the finished note, and a note whose owned text no longer gives it was edited by the person (the old
//! file is then kept as a copy). The text is built exactly as `Existing::owned_text` of today's `zammad/note.rs` does.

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

/// The person changed a part the add-on owns since the host wrote the note (EXT-098). A note without its hash cannot be
/// told apart, so it counts as changed. A family with no hash key has no fingerprint and so no edit to tell (EXT-111).
pub fn edited(layout: &NoteLayout, e: &Existing) -> bool {
    layout.hash().is_some() && e.hash.as_deref() != Some(&fingerprint(&owned_text(layout, e)))
}
