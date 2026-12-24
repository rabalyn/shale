//! What Shale last wrote to each diagram file (EXT-357): one fingerprint per file, kept in the app data and never in the vault. Bytes that do not
//! have it are not Shale's and get a copy in the trash before they are replaced. A missing or unreadable entry counts as not Shale's, so losing this
//! folder only makes a copy more.

use crate::vault::Stamp;
use std::path::{Path, PathBuf};

/// The entry of the diagram file `abs`.
fn entry(data_root: &Path, abs: &Path) -> PathBuf {
    let file = crate::known_vaults::canonical(abs);
    data_root.join("diagram-written").join(Stamp::of_bytes(file.as_os_str().as_encoded_bytes()).token())
}

pub(in crate::app) fn read(data_root: &Path, abs: &Path) -> Option<Stamp> {
    Stamp::from_token(&crate::fsutil::read_to_string(&entry(data_root, abs)).ok()?)
}

/// Keeps `stamp` for `abs`. A failure is not told: the next write then makes a copy it would not need.
pub(in crate::app) fn record(data_root: &Path, abs: &Path, stamp: Stamp) {
    let file = entry(data_root, abs);
    let made = file.parent().map_or(Ok(()), std::fs::create_dir_all);
    let _ = made.and_then(|()| crate::fsutil::write_atomic_private(&file, stamp.token().as_bytes()));
}
