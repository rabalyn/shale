//! Where the typed code stays on a device (SYNC-216): the system keyring; without any keyring a
//! file of its own outside the vault that only its owner can read; with a keyring that refuses,
//! only in memory for this run.

use crate::secret::Secret;
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use zeroize::Zeroizing;

const FILE: &str = "key";
/// Says that the key of this folder is in the keyring, so that a missing keyring is not taken for "off".
const IN_KEYRING: &str = "in-keyring";
const FIELD: &str = "key";

/// Where [`save`] put the code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    Keyring,
    /// There is no keyring: the person is told.
    File,
    /// The keyring refused: for this run only, the person is told.
    Memory,
}

/// The codes a keyring refused, by vault ID.
static MEMORY: Mutex<Option<HashMap<String, Secret>>> = Mutex::new(None);

fn memory() -> MutexGuard<'static, Option<HashMap<String, Secret>>> {
    MEMORY.lock().unwrap_or_else(|e| e.into_inner())
}

fn account(vault_id: &str) -> String {
    format!("trail:{vault_id}")
}

/// Keeps the code of the vault; `dir` is this vault's folder of the trail outside the vault.
pub fn save(vault_id: &str, dir: &Path, code: &str) -> Result<Kept, String> {
    let failed = |e: io::Error| format!("The key could not be kept: {e}");
    if !crate::secrets::keyring_available() {
        std::fs::create_dir_all(dir).and_then(|()| crate::fsutil::write_atomic_private(&dir.join(FILE), code.as_bytes())).map_err(failed)?;
        remove(&dir.join(IN_KEYRING)).map_err(failed)?;
        memory().get_or_insert_with(HashMap::new).remove(vault_id);
        return Ok(Kept::File);
    }
    if !into_keyring(vault_id, dir, code).map_err(failed)? {
        memory().get_or_insert_with(HashMap::new).insert(vault_id.to_string(), Secret::new(code));
        return Ok(Kept::Memory);
    }
    memory().get_or_insert_with(HashMap::new).remove(vault_id);
    Ok(Kept::Keyring)
}

/// Puts the code into the keyring; false: it refused. Only once it has confirmed it, a key file is
/// removed and the folder says where the key is.
fn into_keyring(vault_id: &str, dir: &Path, code: &str) -> io::Result<bool> {
    if !crate::secrets::set_addon_secret(crate::registry::CORE, &account(vault_id), FIELD, code) {
        return Ok(false);
    }
    std::fs::create_dir_all(dir)?;
    crate::fsutil::write_atomic_private(&dir.join(IN_KEYRING), b"")?;
    remove(&dir.join(FILE))?;
    Ok(true)
}

fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The code in the key file of a device without a keyring.
fn from_file(dir: &Path) -> Result<Option<Zeroizing<String>>, String> {
    match crate::fsutil::read_to_string(dir.join(FILE)).map(Zeroizing::new) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("The key could not be read: {e}")),
    }
}

pub fn load(vault_id: &str, dir: &Path) -> Result<Option<Secret>, String> {
    if let Some(s) = memory().as_ref().and_then(|m| m.get(vault_id)) {
        return Ok(Some(s.clone()));
    }
    if !crate::secrets::keyring_available() {
        return match from_file(dir)? {
            Some(text) => Ok(Some(Secret::new(text.trim()))),
            None if dir.join(IN_KEYRING).exists() => Err("The key of the list of private notes is in the system keyring, which is not there now".into()),
            None => Ok(None),
        };
    }
    if let Some(code) = crate::secrets::addon_secret_answer(crate::registry::CORE, &account(vault_id), FIELD).map_err(|_| "The keyring did not answer".to_string())? {
        return Ok(Some(code));
    }
    // kept in a file while there was no keyring: it moves there now, and stays usable if refused
    let Some(text) = from_file(dir)? else { return Ok(None) };
    if let Err(e) = into_keyring(vault_id, dir, text.trim()) {
        tracing::warn!("the key of the list of private notes could not be moved into the keyring: {e}");
    }
    Ok(Some(Secret::new(text.trim())))
}

pub fn forget(vault_id: &str, dir: &Path) -> Result<(), String> {
    if let Some(m) = memory().as_mut() {
        m.remove(vault_id);
    }
    crate::secrets::clear_addon_secret(crate::registry::CORE, &account(vault_id), FIELD);
    remove(&dir.join(IN_KEYRING)).and_then(|()| remove(&dir.join(FILE))).map_err(|e| format!("The key file could not be removed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_dir::TestDir;

    // spec: SYNC-216
    #[test]
    fn sync_216_with_a_keyring_no_file_is_written() {
        let _keyring = crate::secrets::isolated_keyring();
        let dir = TestDir::new("trail-keep-ring");
        assert_eq!(save("vault-ring", dir.path(), "CODE").unwrap(), Kept::Keyring);
        assert!(!dir.join(FILE).exists());
        assert_eq!(load("vault-ring", dir.path()).unwrap().unwrap().expose(), "CODE");
        forget("vault-ring", dir.path()).unwrap();
        assert!(load("vault-ring", dir.path()).unwrap().is_none());
    }

    // spec: SYNC-216, SYNC-224
    #[test]
    fn sync_216_without_a_keyring_the_key_is_in_a_file_of_its_owner_and_is_forgotten() {
        let _keyring = crate::secrets::isolated_keyring();
        crate::secrets::pretend_no_keyring(true);
        let dir = TestDir::new("trail-keep-file");
        let folder = dir.join("state");
        assert_eq!(save("vault-file", &folder, "CODE").unwrap(), Kept::File);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(folder.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(load("vault-file", &folder).unwrap().unwrap().expose(), "CODE");
        forget("vault-file", &folder).unwrap();
        assert!(!folder.join(FILE).exists());
        assert!(load("vault-file", &folder).unwrap().is_none());
        crate::secrets::pretend_no_keyring(false);
    }

    // spec: SYNC-216
    // spec: SYNC-216
    #[test]
    fn sync_216_a_key_in_a_file_moves_into_a_keyring_that_appears_and_is_not_lost_when_it_refuses() {
        let _keyring = crate::secrets::isolated_keyring();
        let dir = TestDir::new("trail-keep-move");
        crate::secrets::pretend_no_keyring(true);
        assert_eq!(save("vault-move", dir.path(), "CODE").unwrap(), Kept::File);
        crate::secrets::pretend_no_keyring(false);
        let account = "trail:vault-move";
        crate::secrets::FAULTS.set_refused(account, FIELD, true);
        assert_eq!(load("vault-move", dir.path()).unwrap().unwrap().expose(), "CODE");
        assert!(dir.join(FILE).exists(), "refused: the file is the only copy");
        crate::secrets::FAULTS.set_refused(account, FIELD, false);
        assert_eq!(load("vault-move", dir.path()).unwrap().unwrap().expose(), "CODE");
        assert!(!dir.join(FILE).exists(), "confirmed by the keyring");
        assert_eq!(load("vault-move", dir.path()).unwrap().unwrap().expose(), "CODE");
        forget("vault-move", dir.path()).unwrap();
        assert!(load("vault-move", dir.path()).unwrap().is_none());
    }

    // spec: SYNC-216
    #[test]
    fn sync_216_a_key_whose_keyring_is_gone_is_said_and_not_taken_for_off() {
        let _keyring = crate::secrets::isolated_keyring();
        let dir = TestDir::new("trail-keep-gone");
        save("vault-gone", dir.path(), "CODE").unwrap();
        crate::secrets::pretend_no_keyring(true);
        assert!(load("vault-gone", dir.path()).is_err());
        crate::secrets::pretend_no_keyring(false);
        forget("vault-gone", dir.path()).unwrap();
        crate::secrets::pretend_no_keyring(true);
        assert!(load("vault-gone", dir.path()).unwrap().is_none(), "stopped is off");
        crate::secrets::pretend_no_keyring(false);
    }

    #[test]
    fn sync_216_a_refusing_keyring_writes_no_file() {
        let _keyring = crate::secrets::isolated_keyring();
        let dir = TestDir::new("trail-keep-refused");
        let account = "trail:vault-refused";
        crate::secrets::FAULTS.set_refused(account, FIELD, true);
        assert_eq!(save("vault-refused", dir.path(), "CODE").unwrap(), Kept::Memory);
        crate::secrets::FAULTS.set_refused(account, FIELD, false);
        assert!(!dir.join(FILE).exists());
        assert_eq!(load("vault-refused", dir.path()).unwrap().unwrap().expose(), "CODE");
        forget("vault-refused", dir.path()).unwrap();
        assert!(load("vault-refused", dir.path()).unwrap().is_none());
    }
}
