//! The packs that a transfer brought stay while the positions move (SYNC-251): a clean-up of the vault (`git gc`, `git repack -a -d`)
//! leaves a pack with a `.keep` file alone. git makes the file, as it does for a fetch of its own, and it goes when the transfer is done.

use super::folder::LEFT_BEHIND;
use super::positions::{is_object_id, read_left};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What a `.keep` file of Shale's says, so that one that was left behind is known again.
const TEXT: &str = "Shale takes over a transfer";

/// The option of `git index-pack` that makes the file.
pub(super) fn option() -> String {
    format!("--keep={TEXT}")
}

/// The `.keep` files of one transfer; they go with the value.
#[derive(Default)]
pub(super) struct Kept(Vec<PathBuf>);

impl Kept {
    /// `said` is what `index-pack` said: `keep` and the name of the pack, when it made the file.
    pub fn add(&mut self, packs: &Path, said: &str) {
        if let Some(name) = said.trim().strip_prefix("keep\t").filter(|n| is_object_id(n)) {
            self.0.push(packs.join(format!("pack-{name}.keep")));
        }
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        for file in &self.0 {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// Remove the `.keep` files that a Shale which was ended in the middle left in the folder `packs`. Another sync may be at work now, so
/// only old ones go; until then they do no harm.
pub(super) fn sweep(packs: &Path, now: SystemTime) {
    let old = |e: &std::fs::DirEntry| e.metadata().and_then(|m| m.modified()).is_ok_and(|m| now.duration_since(m).is_ok_and(|age| age > LEFT_BEHIND));
    for entry in std::fs::read_dir(packs).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        if name.ends_with(".keep") && old(&entry) && read_left(packs, &name, 1 << 10).is_ok_and(|t| t.is_some_and(|t| t.trim_ascii() == TEXT.as_bytes())) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
