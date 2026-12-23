//! The keys derived from the trail's key and what they make: the key ID of a file, the ID of a note
//! and the value of a version (SYNC-216, SYNC-219). No function gives a name, path or text back.

use super::code::KEY_BYTES;
use aws_lc_rs::{hkdf, hmac};
use std::path::Path;
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

/// An ID of a note or the value of a version: 128 bits of a keyed hash.
pub type Id = [u8; 16];
/// The key ID in a file's header.
pub type KeyId = [u8; 8];

const SALT: &[u8] = b"shale trail v1";

/// The keys of one trail.
pub struct Keys {
    /// Makes the key of one file from the file's salt.
    pub file: Zeroizing<[u8; 32]>,
    note: hmac::Key,
    value: hmac::Key,
    id: KeyId,
}

/// HKDF-SHA-256 of `secret` for the purpose `info`.
pub fn derive(secret: &[u8], salt: &[u8], info: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut out = Zeroizing::new([0u8; 32]);
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(secret);
    // (32 bytes is the length of the hash, always possible)
    let made = prk.expand(&[info], hkdf::HKDF_SHA256).and_then(|okm| okm.fill(&mut out[..]));
    assert!(made.is_ok(), "HKDF gives 32 bytes");
    out
}

fn tag<const N: usize>(key: &hmac::Key, parts: &[&[u8]]) -> [u8; N] {
    let mut c = hmac::Context::with_key(key);
    for p in parts {
        c.update(p);
    }
    let t = c.sign();
    std::array::from_fn(|i| t.as_ref()[i])
}

impl Keys {
    pub fn new(key: &[u8; KEY_BYTES]) -> Keys {
        let hmac_key = |info: &[u8]| hmac::Key::new(hmac::HMAC_SHA256, &derive(key, SALT, info)[..]);
        Keys { file: derive(key, SALT, b"file"), note: hmac_key(b"note id"), value: hmac_key(b"version"), id: tag(&hmac_key(b"key id"), &[b"key id"]) }
    }

    pub fn id(&self) -> KeyId {
        self.id
    }

    /// The ID of the note at this vault path: `/` between folders, Unicode NFC, so two systems agree.
    pub fn note_id(&self, rel: &Path) -> Id {
        let path: String = crate::vault::rel_to_string(rel).nfc().collect();
        tag(&self.note, &[b"path\0", path.as_bytes()])
    }

    /// The second ID of a contact that a source numbered (`zammad-user-id`), from its book's folder.
    pub fn source_id(&self, book: &str, number: &str) -> Id {
        let book: String = book.nfc().collect();
        tag(&self.note, &[b"source\0", book.as_bytes(), b"\0", number.as_bytes()])
    }

    /// The value of a version: a byte order mark does not count, CRLF reads as LF.
    pub fn version(&self, text: &[u8]) -> Id {
        let mut rest = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
        let mut c = hmac::Context::with_key(&self.value);
        while let Some(at) = rest.windows(2).position(|w| w == b"\r\n") {
            c.update(&rest[..at]);
            rest = &rest[at + 1..];
        }
        c.update(rest);
        let t = c.sign();
        std::array::from_fn(|i| t.as_ref()[i])
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;

    pub(crate) fn keys(seed: u8) -> Keys {
        Keys::new(&[seed; KEY_BYTES])
    }

    // spec: SYNC-216
    #[test]
    fn sync_216_the_subkeys_differ_and_depend_on_the_key() {
        let (a, b) = (keys(1), keys(2));
        assert_ne!(a.id(), b.id());
        assert_ne!(a.file, b.file);
        let p = PathBuf::from("Book").join("Ada.md");
        assert_ne!(a.note_id(&p), b.note_id(&p));
        assert_ne!(a.version(b"x"), b.version(b"x"));
        assert_ne!(a.note_id(&p), a.version(b"Book/Ada.md"), "the purposes do not share a key");
        assert_eq!(keys(1).note_id(&p), a.note_id(&p));
    }

    // spec: SYNC-219
    #[test]
    fn sync_219_crlf_and_a_byte_order_mark_compare_equal() {
        let k = keys(1);
        assert_eq!(k.version(b"\xef\xbb\xbfa\r\nb\r\n"), k.version(b"a\nb\n"));
        assert_ne!(k.version(b"a\rb"), k.version(b"a\nb"));
        assert_ne!(k.version(b"a\n"), k.version(b"a"));
        assert_eq!(k.version(b"a\r\n\r\n"), k.version(b"a\n\n"));
    }

    // spec: SYNC-219
    #[test]
    fn sync_219_a_path_in_two_unicode_forms_has_one_id() {
        let k = keys(1);
        assert_eq!(k.note_id(Path::new("\u{e9}.md")), k.note_id(Path::new("e\u{301}.md")));
        assert_ne!(k.source_id("Book", "7"), k.source_id("Book", "8"));
        assert_ne!(k.source_id("Book", "7"), k.source_id("Other", "7"));
    }
}
