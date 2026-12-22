//! The yes that the person gives once per vault to something that writes into it: Paperless (DMS-043, ADR-0061) and the download of a link
//! source (EXT-449). One file per asker, one vault path per line. The answer is device-local on purpose: a vault that arrives with a server
//! in its settings must not carry the consent with it. It is replaced by the per-extension consent of #810.

use std::path::{Path, PathBuf};

/// The most vaults one file remembers.
const MAX_VAULTS: usize = 1000;

/// Where the answers of `asker` are kept: `<data folder>/shale/<asker>.txt`. Only letters, digits, `-` and `_` of the name are used.
fn file(asker: &str) -> PathBuf {
    let name: String = asker.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join(format!("{name}.txt"))
}

fn key(root: &Path) -> String {
    root.to_string_lossy().replace('\n', " ")
}

/// Did the person allow `asker` to write into this vault?
pub fn given(asker: &str, root: &Path) -> bool {
    given_in(&file(asker), root)
}

/// Remember the yes of `asker` for this vault.
pub fn give(asker: &str, root: &Path) -> std::io::Result<()> {
    give_in(&file(asker), root)
}

fn given_in(file: &Path, root: &Path) -> bool {
    let Ok(text) = crate::limits::read_capped_to_string(file, 1 << 20) else { return false };
    let k = key(root);
    text.lines().any(|l| l == k)
}

/// One answer is added at a time: the file is read, extended and written again, so two answers given at once (two windows, or the
/// tests of one process) would otherwise overwrite each other and one vault would be asked again.
static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn give_in(file: &Path, root: &Path) -> std::io::Result<()> {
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
#[path = "vault_consent_tests.rs"]
mod tests;
