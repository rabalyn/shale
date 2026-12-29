//! The shape of a file of the trail of private notes (SYNC-218), here so that the check before a push
//! can tell one from any other file below the trail's folder without opening it (SYNC-226).

use std::path::Path;

/// The folder of the trail, vault-relative.
pub const FOLDER: &str = ".shale/trail";
pub const EXTENSION: &str = ".trail";
pub const MAGIC: &[u8; 10] = b"SHALETRL\0\0";
pub const VERSION: u8 = 1;
/// The bytes in front of the cipher text: magic, version, key ID, generation, salt, nonce.
pub const HEADER: usize = MAGIC.len() + 1 + 8 + 4 + 16 + 12;
pub const TAG: usize = 16;
pub const MIN_PLAIN: usize = 4096;
pub const MAX_PLAIN: usize = 1 << 24;

/// The bytes have the exact shape: magic, version, and a padded length.
pub fn shaped(bytes: &[u8]) -> bool {
    let Some(plain) = bytes.len().checked_sub(HEADER + TAG) else { return false };
    bytes.starts_with(MAGIC) && bytes[MAGIC.len()] == VERSION && (MIN_PLAIN..=MAX_PLAIN).contains(&plain) && plain.is_power_of_two()
}

/// The device ID a file name names: 16 hex digits, then `.trail` or the words of a conflict copy.
pub fn device_of(name: &str) -> Option<&str> {
    let rest = name.strip_suffix(EXTENSION)?;
    let id = rest.get(..16)?;
    let tail = &rest[16..];
    (id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) && (tail.is_empty() || tail.starts_with(' '))).then_some(id)
}

/// `path` (vault-relative) lies below the trail's folder.
pub fn below(path: &Path) -> bool {
    path != Path::new(FOLDER) && path.starts_with(FOLDER)
}

/// `path` is a file of the trail by its name and `bytes` by their shape.
pub fn is_one(path: &Path, bytes: &[u8]) -> bool {
    path.parent() == Some(Path::new(FOLDER)) && path.file_name().and_then(|n| n.to_str()).and_then(device_of).is_some() && shaped(bytes)
}
