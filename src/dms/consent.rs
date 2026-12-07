//! The stopgap consent to write a document of the server into the vault (DMS-043, ADR-0061): the first download in a vault asks,
//! once, and the answer is kept for that vault on this computer. It is the question the mail import asks before it writes
//! mail, until the per-extension consent of #810 replaces it (then this file and its stored answers are removed). The answer is
//! device-local on purpose: a vault that arrives with a Paperless server in its settings must not carry the consent with it.

use std::path::{Path, PathBuf};

/// The most vaults one file remembers.
const MAX_VAULTS: usize = 1000;

/// Where the answers are kept: one vault path per line.
fn file() -> PathBuf {
    crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("paperless-consent.txt")
}

fn key(root: &Path) -> String {
    root.to_string_lossy().replace('\n', " ")
}

/// Did the person allow Paperless files in this vault?
pub fn given(root: &Path) -> bool {
    given_in(&file(), root)
}

/// Remember the yes for this vault.
pub fn give(root: &Path) -> std::io::Result<()> {
    give_in(&file(), root)
}

pub(crate) fn given_in(file: &Path, root: &Path) -> bool {
    let Ok(text) = crate::limits::read_capped_to_string(file, 1 << 20) else { return false };
    let k = key(root);
    text.lines().any(|l| l == k)
}

/// One answer is added at a time: the file is read, extended and written again, so two answers given at once (two windows, or the
/// tests of one process) would otherwise overwrite each other and one vault would be asked again.
static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn give_in(file: &Path, root: &Path) -> std::io::Result<()> {
    let _one_at_a_time = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    if given_in(file, root) {
        return Ok(());
    }
    let mut lines: Vec<String> = crate::limits::read_capped_to_string(file, 1 << 20).map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default();
    lines.push(key(root));
    let skip = lines.len().saturating_sub(MAX_VAULTS);
    let text = lines[skip..].join("\n") + "\n";
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::fsutil::write_atomic_follow(file, text.as_bytes())
}

#[cfg(test)]
#[path = "consent_tests.rs"]
mod tests;
