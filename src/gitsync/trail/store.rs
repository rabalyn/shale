//! The files of the trail, and **the only code that writes them** (SYNC-217, SYNC-218, SYNC-221,
//! SYNC-224): this device's own file in the vault, and what this device keeps outside of it.

use super::format::{self, Header, Trail, Unreadable, MAX_FILE};
use super::keys::{KeyId, Keys};
use super::scan::State;
use crate::fsutil::Replaced;
use crate::git::trail_file::EXTENSION;
pub use crate::git::trail_file::{device_of, FOLDER};
use crate::git::TreeGuard;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// The most files that are read.
const MAX_FILES: usize = 64;
const STATE: &str = "state.json";
const MAX_STATE: usize = 32 << 20;

pub fn folder(vault: &Path) -> PathBuf {
    FOLDER.split('/').fold(vault.to_path_buf(), |p, part| p.join(part))
}

/// The folder outside of every vault for what belongs to the vault with this ID: the key file.
pub fn key_dir(vault_id: &str) -> PathBuf {
    crate::git::history::default_root().with_file_name("trail").join(vault_id)
}

/// The folder for the state of one vault folder; it holds paths of notes. Per folder, not per
/// vault ID: two copies of a vault on one computer are two devices.
pub fn state_dir(vault_id: &str, vault: &Path) -> PathBuf {
    let folder = vault.canonicalize().unwrap_or_else(|_| vault.to_path_buf());
    let hash = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, folder.as_os_str().as_encoded_bytes());
    key_dir(vault_id).join(hash.as_ref()[..8].iter().map(|b| format!("{b:02x}")).collect::<String>())
}

fn own_path(vault: &Path, device: &str) -> PathBuf {
    folder(vault).join(format!("{device}{EXTENSION}"))
}

/// The files of the folder.
#[derive(Default)]
pub struct Folder {
    /// (device, header, content) of the files that open, a device's own file before its copies.
    pub files: Vec<(String, Header, Trail)>,
    /// The headers of all files that look like the trail, also those that do not open.
    pub headers: Vec<Header>,
    /// The names of the files that were left out.
    pub bad: Vec<String>,
}

impl Folder {
    /// The newest generation of any file.
    pub fn newest(&self) -> u32 {
        self.headers.iter().map(|h| h.generation).max().unwrap_or(0)
    }

    /// The newest generation of a file of the key `id`.
    pub fn generation_of(&self, id: KeyId) -> Option<u32> {
        self.headers.iter().filter(|h| h.key_id == id).map(|h| h.generation).max()
    }
}

/// The bytes of a file of the folder, none when there is no such file.
fn bytes_of(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if !m.is_file() => Err(io::ErrorKind::InvalidData.into()),
        Ok(_) => crate::fsutil::read_small(path, MAX_FILE + 1).map(Some).ok_or_else(|| io::ErrorKind::InvalidData.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Reads every file of the trail that is there. Nothing is changed or deleted.
pub fn read(vault: &Path, keys: &Keys) -> Result<Folder, String> {
    let dir = folder(vault);
    let refused = |e: io::Error| format!("The trail's folder could not be read: {e}");
    crate::fsutil::ensure_no_links(vault, &dir).map_err(refused)?;
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Folder::default()),
        Err(e) => return Err(refused(e)),
    };
    let mut names: Vec<String> = entries.filter_map(|e| e.ok()?.file_name().into_string().ok()).filter(|n| n.ends_with(EXTENSION)).collect();
    // (`<id>.trail` sorts after `<id> (…).trail` by bytes, so copies are told apart by their length)
    names.sort_by_key(|n| (n.get(..16).map(str::to_string), n.len(), n.clone()));
    let mut found = Folder::default();
    for name in names {
        let Some(device) = device_of(&name).filter(|_| found.headers.len() < MAX_FILES) else {
            found.bad.push(name);
            continue;
        };
        let Ok(Some(bytes)) = bytes_of(&dir.join(&name)) else {
            found.bad.push(name);
            continue;
        };
        found.headers.extend(format::header(&bytes));
        match format::decode(keys, device, &bytes) {
            Ok((head, trail)) => found.files.push((device.to_string(), head, trail)),
            Err(_) => found.bad.push(name),
        }
    }
    found.bad.sort();
    Ok(found)
}

/// This device's own file.
pub enum Own {
    /// There is none.
    None,
    /// It opens: its bytes (for the checked replace), header and content.
    Is(Vec<u8>, Header, Trail),
    /// It is there and does not open. It is never written over (SYNC-217).
    Closed(Unreadable),
}

pub fn own(vault: &Path, keys: &Keys, device: &str) -> Result<Own, String> {
    let path = own_path(vault, device);
    match bytes_of(&path) {
        Ok(None) => Ok(Own::None),
        Ok(Some(bytes)) => Ok(match format::decode(keys, device, &bytes) {
            Ok((head, trail)) => Own::Is(bytes, head, trail),
            Err(e) => Own::Closed(e),
        }),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => Ok(Own::Closed(Unreadable::Format)),
        Err(e) => Err(format!("The trail of this device could not be read: {e}")),
    }
}

/// Writes this device's file: `expected` is what [`own`] read, none for a new file. A file that
/// is not that any more is left as it is.
pub fn write_own(tree: &TreeGuard, vault: &Path, device: &str, expected: Option<&[u8]>, bytes: &[u8]) -> Result<(), String> {
    tree.covers(vault).map_err(|e| e.to_string())?;
    let path = own_path(vault, device);
    let failed = |e: io::Error| format!("The trail could not be written: {e}");
    crate::fsutil::ensure_no_links(vault, &path).map_err(failed)?;
    std::fs::create_dir_all(folder(vault)).map_err(failed)?;
    let changed = || "The trail changed while it was written; it is left as it is".to_string();
    match expected {
        None => crate::fsutil::create_new(&path, bytes).map_err(failed),
        Some(old) => match crate::fsutil::replace_if_unchanged_in(vault, &path, Some(old), bytes).map_err(failed)? {
            Replaced::Done => Ok(()),
            Replaced::Changed { kept: None } => Err(changed()),
            // another program's version is not at its path any more: never a clean write
            Replaced::Changed { kept: Some(theirs) } | Replaced::Swapped { theirs } => Err(format!("{}; another program's version is kept as {}", changed(), theirs.display())),
        },
    }
}

/// Deletes this device's own file, and no other (SYNC-224).
pub fn delete_own(tree: &TreeGuard, vault: &Path, device: &str) -> Result<(), String> {
    tree.covers(vault).map_err(|e| e.to_string())?;
    let path = own_path(vault, device);
    let failed = |e: io::Error| format!("The trail could not be deleted: {e}");
    match bytes_of(&path).map_err(failed)? {
        None => Ok(()),
        Some(bytes) => match crate::fsutil::remove_if_unchanged_in(vault, &path, &bytes).map_err(failed)? {
            true => Ok(()),
            false => Err("The trail changed while it was deleted; it is left as it is".into()),
        },
    }
}

/// What this device keeps about one vault, outside of it.
#[derive(Serialize, Deserialize, Default, PartialEq, Eq, Clone, Debug)]
pub struct Local {
    pub device: String,
    /// The ID of the key `generation` and `seen` belong to.
    pub key: Option<KeyId>,
    pub generation: u32,
    pub seen: State,
}

impl Local {
    /// The kept state; none yet is an empty one. A damaged one is an error: starting empty would
    /// lose the history of renames and give every note a new first entry.
    pub fn load(dir: &Path) -> Result<Local, String> {
        let path = dir.join(STATE);
        match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Local::default()),
            Err(e) => return Err(format!("What this device saw of the private notes could not be read: {e}")),
            Ok(_) => {}
        }
        let damaged = || format!("“{}” is damaged; delete it to start the trail of this device anew", path.display());
        let bytes = crate::fsutil::read_small(&path, MAX_STATE).ok_or_else(damaged)?;
        serde_json::from_slice(&bytes).map_err(|_| damaged())
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let failed = |e: io::Error| format!("What this device saw of the private notes could not be kept: {e}");
        std::fs::create_dir_all(dir).map_err(failed)?;
        let text = serde_json::to_vec(self).map_err(|e| failed(e.into()))?;
        crate::fsutil::write_atomic_private(&dir.join(STATE), &text).map_err(failed)
    }

    /// The state is that of the key `id` from now on: what another key saw counts for nothing.
    pub fn take(&mut self, id: KeyId) {
        if self.key != Some(id) {
            self.key = Some(id);
            self.generation = 0;
            self.seen.clear();
        }
    }

    /// Takes a new device ID.
    pub fn renew(&mut self) -> Result<(), String> {
        self.device = crate::random::random_bytes(8)?.iter().map(|b| format!("{b:02x}")).collect();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::format::tests::record_of;
    use super::super::keys::tests::keys;
    use super::*;
    use crate::git::TreeLock;
    use test_dir::TestDir;

    const DEVICE: &str = "0123456789abcdef";

    fn bytes(generation: u32, note: u8) -> Vec<u8> {
        format::encode(&keys(1), DEVICE, generation, &Trail { computer: "a".into(), records: vec![record_of(note, 1, 1)] }).unwrap()
    }

    // spec: SYNC-218, SYNC-221
    #[test]
    fn sync_221_every_file_is_read_copies_too_and_bad_ones_are_named_and_left() {
        let dir = TestDir::new("trail-read");
        let v = dir.path();
        let tree = TreeLock::for_vault(v).hold();
        write_own(&tree, v, DEVICE, None, &bytes(2, 1)).unwrap();
        std::fs::write(folder(v).join(format!("{DEVICE} (conflict 2026).trail")), bytes(1, 2)).unwrap();
        std::fs::write(folder(v).join("fedcba9876543210.trail"), b"text").unwrap();
        std::fs::write(folder(v).join("notes.trail"), bytes(1, 3)).unwrap();
        let got = read(v, &keys(1)).unwrap();
        assert_eq!(got.files.iter().map(|f| f.2.records[0].note[0]).collect::<Vec<_>>(), [1, 2], "the own file first");
        assert_eq!(got.bad, ["fedcba9876543210.trail", "notes.trail"]);
        assert_eq!(got.newest(), 2);
        assert_eq!(got.generation_of(keys(1).id()), Some(2));
        assert_eq!(got.generation_of(keys(2).id()), None);
        assert_eq!(std::fs::read(folder(v).join("fedcba9876543210.trail")).unwrap(), b"text");
        assert!(read(v, &keys(2)).unwrap().files.is_empty());
    }

    // spec: SYNC-217, SYNC-218
    #[test]
    fn sync_218_a_file_that_changed_meanwhile_is_not_replaced() {
        let dir = TestDir::new("trail-changed");
        let v = dir.path();
        let tree = TreeLock::for_vault(v).hold();
        let first = bytes(1, 1);
        write_own(&tree, v, DEVICE, None, &first).unwrap();
        assert!(write_own(&tree, v, DEVICE, None, &bytes(1, 2)).is_err(), "not over an existing file");
        assert!(write_own(&tree, v, DEVICE, Some(b"something else"), &bytes(1, 2)).is_err());
        assert_eq!(std::fs::read(own_path(v, DEVICE)).unwrap(), first);
        assert!(matches!(own(v, &keys(2), DEVICE).unwrap(), Own::Closed(Unreadable::Key)));
        assert!(matches!(own(v, &keys(1), DEVICE).unwrap(), Own::Is(..)));
    }

    // spec: SYNC-218 (DATA-003)
    #[test]
    fn sync_218_a_version_that_cannot_be_put_back_is_an_error_that_names_it() {
        use shale_fsio::fault::{self, Fault, Step};
        let dir = TestDir::new("trail-swapped");
        let v = dir.path();
        let tree = TreeLock::for_vault(v).hold();
        let first = bytes(1, 1);
        write_own(&tree, v, DEVICE, None, &first).unwrap();
        let path = own_path(v, DEVICE);
        let armed = fault::arm(Step::Exchange, 0, Fault::Run(Box::new(move || std::fs::write(&path, "theirs").unwrap())));
        fault::also(Step::Exchange, 1, Fault::Error);
        let said = write_own(&tree, v, DEVICE, Some(&first), &bytes(1, 2));
        drop(armed);
        let said = said.unwrap_err();
        let kept: Vec<_> = std::fs::read_dir(folder(v)).unwrap().map(|e| e.unwrap().path()).filter(|p| std::fs::read(p).unwrap() == b"theirs").collect();
        assert_eq!(kept.len(), 1, "the other version is still there");
        assert!(said.contains(&kept[0].display().to_string()), "{said}");
    }

    // spec: SYNC-218
    #[test]
    fn sync_218_a_write_that_fails_leaves_what_is_there() {
        let dir = TestDir::new("trail-failed");
        let v = dir.path();
        let tree = TreeLock::for_vault(v).hold();
        std::fs::create_dir_all(own_path(v, DEVICE)).unwrap();
        assert!(write_own(&tree, v, DEVICE, None, &bytes(1, 1)).is_err());
        assert!(own_path(v, DEVICE).is_dir());
        assert!(matches!(own(v, &keys(1), DEVICE).unwrap(), Own::Closed(Unreadable::Format)));
    }

    // spec: SYNC-224
    #[test]
    fn sync_224_only_the_own_file_is_deleted() {
        let dir = TestDir::new("trail-delete");
        let v = dir.path();
        let tree = TreeLock::for_vault(v).hold();
        write_own(&tree, v, DEVICE, None, &bytes(1, 1)).unwrap();
        let other = folder(v).join("fedcba9876543210.trail");
        std::fs::write(&other, bytes(1, 1)).unwrap();
        delete_own(&tree, v, DEVICE).unwrap();
        assert!(!own_path(v, DEVICE).exists() && other.exists());
        delete_own(&tree, v, DEVICE).unwrap();
    }

    // spec: SYNC-218 (SEC-047)
    #[cfg(unix)]
    #[test]
    fn sync_218_a_link_in_the_place_of_the_folder_is_refused() {
        let dir = TestDir::new("trail-link");
        let (v, outside) = (dir.join("vault"), dir.join("outside"));
        std::fs::create_dir_all(v.join(".shale")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, folder(&v)).unwrap();
        let tree = TreeLock::for_vault(&v).hold();
        assert!(write_own(&tree, &v, DEVICE, None, &bytes(1, 1)).is_err());
        assert!(read(&v, &keys(1)).is_err());
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    }

    // spec: SYNC-220
    #[test]
    fn sync_220_a_damaged_state_is_an_error_and_not_an_empty_one() {
        let dir = TestDir::new("trail-state");
        assert_eq!(Local::load(dir.path()).unwrap(), Local::default());
        let mut local = Local { generation: 3, ..Default::default() };
        local.renew().unwrap();
        assert_eq!(local.device.len(), 16);
        local.save(dir.path()).unwrap();
        assert_eq!(Local::load(dir.path()).unwrap(), local);
        std::fs::write(dir.join(STATE), "{").unwrap();
        assert!(Local::load(dir.path()).is_err());
    }
}
