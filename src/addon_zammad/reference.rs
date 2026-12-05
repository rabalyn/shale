//! The notes that today's sync of `src/zammad/` writes, as golden files (EXT-097, EXT-109, the owner's requirement of #1020 that the notes of
//! the add-on are byte for byte those of the built-in Zammad). A [`Reference`] answers like [`super::old::Old`] did (`server`, `run`,
//! `notes`, `files`, `write`, `read`), but from the files of `src/addon_zammad/golden/<case>/<step>/`, a snapshot of the vault of today's
//! sync after each of its runs (the notes and the files below the account's folder, the address of the pretend server written as
//! `http://zammad.test`), so the comparison goes on when `src/zammad/` is gone.
//!
//! The golden files are made from today's sync by running the three cases of `sync_tests` with `SHALE_BLESS_GOLDEN=1`:
//! `SHALE_BLESS_GOLDEN=1 cargo nextest run -E 'test(/^addon_zammad::sync_tests::/)'`. Then a `Reference` also runs [`Old`] and, after each
//! `run`, writes the snapshot of its vault into the step's folder (the folder is emptied first); without the variable it only reads them.
//! **Until a case has its folder of golden files** a `Reference` runs [`Old`] too and keeps the snapshots in a temporary folder, so the
//! comparison with today's sync goes on unchanged. `run` counts a step in every mode, so a case reads the snapshot of its n-th run. A `write` (the person's edit in an editor) is applied
//! to the vault of today's sync only: the snapshot after the next `run` has it.

use super::kit::{files_below, notes, CONTACTS, FOLDER, MY_EDIT};
use super::old::Old;
use crate::zammad::fake_server::State;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use test_dir::TestDir;

/// The variable that makes the three cases write their golden files from today's sync.
pub(crate) const BLESS: &str = "SHALE_BLESS_GOLDEN";

/// The address the notes of the golden files name their server by (what `same_server` writes for both sides of a comparison).
const SERVER: &str = "http://zammad.test";

/// `src/addon_zammad/golden`.
fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("addon_zammad").join("golden")
}

fn blessing() -> bool {
    std::env::var_os(BLESS).is_some_and(|v| v == "1")
}

/// One case's reference: the snapshots of today's sync after each run.
pub(crate) struct Reference {
    case: String,
    /// the runs so far; the folder of the current snapshot is `<case>/<step>`
    step: usize,
    /// today's sync, while the golden files are made and until a case has them
    live: Option<Old>,
    /// where the snapshots are while the case has no golden files and they are not being made; none: the golden folder
    scratch: Option<TestDir>,
}

impl Reference {
    pub(crate) fn new(case: &str) -> Reference {
        let bless = blessing();
        let live = bless || !golden_dir().join(case).is_dir();
        Reference { case: case.to_string(), step: 0, live: live.then(|| Old::new(case)), scratch: (live && !bless).then(|| TestDir::new(&format!("addon-zammad-ref-{case}"))) }
    }

    /// The cap of a downloaded file in MB, which the case sets in both sides.
    pub(crate) fn set_max_file_mb(&mut self, mb: u32) {
        if let Some(old) = &mut self.live {
            old.account.max_file_mb = mb;
        }
    }

    /// Runs `f` on the data of today's pretend server (only when the golden files are made).
    pub(crate) fn server(&self, f: impl FnOnce(&mut State)) {
        if let Some(old) = &self.live {
            old.server(f);
        }
    }

    /// A run of today's sync that the person said yes to, and the snapshot of its vault; the next folder of the case.
    pub(crate) fn run(&mut self) {
        self.step += 1;
        let Some(old) = &self.live else { return };
        old.run();
        let dir = self.snapshot_dir();
        let _ = std::fs::remove_dir_all(&dir);
        // (a conflict copy is named by the minute it was made in; the cases compare the notes without it)
        for rel in old.files().into_iter().chain(old.contact_files()).filter(|rel| !rel.contains(MY_EDIT)) {
            let bytes = old.read(&rel);
            let bytes = if rel.ends_with(".md") { String::from_utf8_lossy(&bytes).replace(&old.base(), SERVER).into_bytes() } else { bytes };
            let to = dir.join(&rel);
            std::fs::create_dir_all(to.parent().expect("a file has a folder")).expect("make the folder of a golden file");
            std::fs::write(&to, bytes).expect("write a golden file");
        }
    }

    /// The folder of the snapshot of the current step.
    fn snapshot_dir(&self) -> PathBuf {
        let root = self.scratch.as_ref().map_or_else(golden_dir, |d| d.to_path_buf());
        root.join(&self.case).join(format!("{:02}", self.step))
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

    /// The attribute of a user that holds the organisation's user ID, which the case sets in both sides (ZAM-063).
    pub(crate) fn set_user_id_field(&mut self, attr: &str) {
        if let Some(old) = &mut self.live {
            old.account.user_id_field = attr.to_string();
        }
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

    /// Replaces a note of the vault of today's sync by `text`, as the person does in an editor (the golden files have the edit in the
    /// snapshot of the next run).
    pub(crate) fn write(&self, rel: &str, text: &str) {
        if let Some(old) = &self.live {
            // (the text is the one of a snapshot, which names the server `http://zammad.test`; in the vault of today's sync the note names
            // its real address, and a note with another `zammad-url` is an edit of an owned part, which today's sync keeps as a copy)
            old.write(rel, &text.replace(SERVER, &old.base()));
        }
    }

    /// Puts every file of the current snapshot into the vault `root` as the sync of today left it there, the notes naming `base` as their server.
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
        std::fs::read(&path).unwrap_or_else(|e| panic!("golden file {}: {e} (made with {BLESS}=1, see reference.rs)", path.display()))
    }
}
