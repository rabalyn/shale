//! The notes that the sync of the built-in Zammad (`src/zammad/`, deleted in #1020) wrote, as golden files (EXT-097, EXT-109, the owner's
//! requirement of #1020 that the notes of the add-on are byte for byte those of the built-in Zammad). A [`Reference`] answers for one case
//! (`notes`, `contacts`, `files`, `read`, `copy_to`) from the files of `src/addon_zammad/golden/<case>/<step>/`, a snapshot of the vault
//! of that sync after each of its runs (the notes and the files below the account's folder, the address of the pretend server written as
//! `http://zammad.test`, the conflict copies left out because their names carry the minute they were made in).
//!
//! The files were made from the sync of `src/zammad/` with the three cases of `sync_tests` before it was deleted, from the same server data
//! that the cases give the add-on (the tests of [`super::kit::seed`]). `run` counts a step: a case reads the snapshot of its n-th run. The
//! person's edit of a note between two runs (an editor) is part of the snapshot of the next run, so a case does not repeat it here.

#![cfg(test)]

use super::kit::{files_below, notes, CONTACTS, FOLDER};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The address the notes of the golden files name their server by (what `same_server` writes for both sides of a comparison).
const SERVER: &str = "http://zammad.test";

/// `src/addon_zammad/golden`.
fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("addon_zammad").join("golden")
}

/// One case's reference: the snapshots of the sync of the built-in Zammad after each run.
pub(crate) struct Reference {
    case: String,
    /// the runs so far; the folder of the current snapshot is `<case>/<step>`
    step: usize,
}

impl Reference {
    pub(crate) fn new(case: &str) -> Reference {
        Reference { case: case.to_string(), step: 0 }
    }

    /// A run of the sync that the person said yes to: the next snapshot of the case.
    pub(crate) fn run(&mut self) {
        self.step += 1;
    }

    /// The folder of the snapshot of the current step.
    fn snapshot_dir(&self) -> PathBuf {
        golden_dir().join(&self.case).join(format!("{:02}", self.step))
    }

    /// The notes of the current snapshot, by vault path.
    pub(crate) fn notes(&self) -> BTreeMap<String, String> {
        let dir = self.snapshot_dir();
        notes(&dir, &dir.join("addons").join(FOLDER))
    }

    /// The contact notes of the current snapshot, by vault path.
    pub(crate) fn contacts(&self) -> BTreeMap<String, String> {
        let dir = self.snapshot_dir();
        notes(&dir, &dir.join("addons").join(CONTACTS))
    }

    /// Every file of the current snapshot below the folder of the notes.
    pub(crate) fn files(&self) -> Vec<String> {
        let dir = self.snapshot_dir();
        files_below(&dir, &dir.join("addons").join(FOLDER))
    }

    /// The address of the pretend server as the golden notes name it.
    pub(crate) fn base(&self) -> String {
        SERVER.to_string()
    }

    /// Puts every file of the current snapshot into the vault `root` as the sync left it there, the notes naming `base` as their server.
    pub(crate) fn copy_to(&self, root: &Path, base: &str) {
        let dir = self.snapshot_dir();
        for rel in files_below(&dir, &dir) {
            let bytes = self.read(&rel);
            let bytes = if rel.ends_with(".md") { String::from_utf8_lossy(&bytes).replace(SERVER, base).into_bytes() } else { bytes };
            let to = root.join(&rel);
            std::fs::create_dir_all(to.parent().expect("a file has a folder")).expect("make the folder of a file");
            std::fs::write(to, bytes).expect("write a file of the snapshot");
        }
    }

    /// The bytes of a file of the current snapshot.
    pub(crate) fn read(&self, rel: &str) -> Vec<u8> {
        let path = self.snapshot_dir().join(rel);
        std::fs::read(&path).unwrap_or_else(|e| panic!("golden file {}: {e}", path.display()))
    }
}
