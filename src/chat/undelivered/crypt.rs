//! The encryption of the file of chat messages that could not leave (SEC-102, CHAT-565, #1477).
//!
//! AES-256-GCM of `aws-lc-rs` through its high-level `RandomizedNonceKey`: each write gets a fresh random 96-bit nonce, which the
//! library draws itself, so a nonce is never used twice with the key. The file is `magic (4) | version (1) | nonce (12) | ciphertext |
//! tag (16)`. The format version and the purpose are the associated data: they are not encrypted, but the tag covers them, so a file of
//! another purpose or format never opens, and a byte changed anywhere makes the whole file fail (no part of a damaged file is used).
//! The key is 32 random bytes; the keyring holds them as 64 hex digits (it keeps text), and they are zeroed wherever Shale holds a copy.

use aws_lc_rs::aead::{Aad, Nonce, RandomizedNonceKey, AES_256_GCM, NONCE_LEN};
use zeroize::Zeroizing;

/// The length of the key in bytes (AES-256).
pub const KEY_BYTES: usize = 32;
const MAGIC: &[u8; 4] = b"SHLU";
/// The format of the file; part of the associated data.
const VERSION: u8 = 1;
/// What the file is for; part of the associated data.
const PURPOSE: &[u8] = b"shale chat messages that could not leave";
/// The length of the GCM tag.
const TAG_BYTES: usize = 16;
/// Magic, version and nonce: what comes before the ciphertext.
const HEADER: usize = MAGIC.len() + 1 + NONCE_LEN;

/// The associated data: the purpose and the format version.
fn aad() -> Vec<u8> {
    let mut a = PURPOSE.to_vec();
    a.push(VERSION);
    a
}

/// A new key of 32 random bytes as 64 lower case hex digits (the form the keyring keeps).
pub fn new_key() -> Result<Zeroizing<String>, String> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = Zeroizing::new(crate::random::random_bytes(KEY_BYTES)?);
    let mut hex = Zeroizing::new(String::with_capacity(KEY_BYTES * 2));
    for b in bytes.iter() {
        hex.push(char::from(HEX[usize::from(b >> 4)]));
        hex.push(char::from(HEX[usize::from(b & 15)]));
    }
    Ok(hex)
}

/// The bytes of a key kept as hex digits; `None` when the text is not exactly 64 hex digits.
pub fn key_bytes(text: &str) -> Option<Zeroizing<[u8; KEY_BYTES]>> {
    if text.len() != KEY_BYTES * 2 || !text.is_ascii() {
        return None;
    }
    let mut out = Zeroizing::new([0u8; KEY_BYTES]);
    for (i, pair) in text.as_bytes().chunks(2).enumerate() {
        let hi = char::from(pair[0]).to_digit(16)?;
        let lo = char::from(pair[1]).to_digit(16)?;
        out[i] = u8::try_from(hi * 16 + lo).ok()?;
    }
    Some(out)
}

/// Encrypt `plain` into the bytes of a file, with a fresh random nonce.
pub fn seal(key: &[u8; KEY_BYTES], plain: &[u8]) -> Result<Vec<u8>, String> {
    let key = RandomizedNonceKey::new(&AES_256_GCM, key).map_err(|_| "the key cannot be used".to_string())?;
    let mut buf = Vec::with_capacity(plain.len() + TAG_BYTES);
    buf.extend_from_slice(plain);
    let nonce = key.seal_in_place_append_tag(Aad::from(aad()), &mut buf).map_err(|_| "the messages could not be encrypted".to_string())?;
    let nonce: &[u8; NONCE_LEN] = nonce.as_ref();
    let mut out = Vec::with_capacity(HEADER + buf.len());
    out.extend_from_slice(MAGIC);
    out.push(VERSION);
    out.extend_from_slice(nonce);
    out.extend_from_slice(&buf);
    Ok(out)
}

/// Decrypt the bytes of a file. Any change of the bytes, another key, another purpose or version, or a cut file is an error; the
/// text of the error says nothing of the content.
pub fn open(key: &[u8; KEY_BYTES], file: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    if file.len() < HEADER + TAG_BYTES || &file[..MAGIC.len()] != MAGIC {
        return Err("it is not a file of Shale's chat messages, or it is cut short".into());
    }
    if file[MAGIC.len()] != VERSION {
        return Err("it was written by another version of Shale".into());
    }
    let nonce = Nonce::try_assume_unique_for_key(&file[MAGIC.len() + 1..HEADER]).map_err(|_| "its header is damaged".to_string())?;
    let key = RandomizedNonceKey::new(&AES_256_GCM, key).map_err(|_| "the key cannot be used".to_string())?;
    let mut buf = Zeroizing::new(file[HEADER..].to_vec());
    let plain_len = key.open_in_place(nonce, Aad::from(aad()), buf.as_mut_slice()).map_err(|_| "it is damaged, or it was written with another key".to_string())?.len();
    buf.truncate(plain_len);
    Ok(buf)
}
