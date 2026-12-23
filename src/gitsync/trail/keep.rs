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
    if crate::secrets::keyring_available() {
        if crate::secrets::set_addon_secret(crate::registry::CORE, &account(vault_id), FIELD, code) {
            memory().get_or_insert_with(HashMap::new).remove(vault_id);
            return Ok(Kept::Keyring);
        }
        memory().get_or_insert_with(HashMap::new).insert(vault_id.to_string(), Secret::new(code));
        return Ok(Kept::Memory);
    }
    std::fs::create_dir_all(dir).and_then(|()| crate::fsutil::write_atomic_private(&dir.join(FILE), code.as_bytes())).map_err(|e| format!("The key could not be kept: {e}"))?;
    Ok(Kept::File)
}

/// The code of the vault, or none. An error: the keyring did not answer, so nobody knows.
pub fn load(vault_id: &str, dir: &Path) -> Result<Option<Secret>, String> {
    if let Some(s) = memory().as_ref().and_then(|m| m.get(vault_id)) {
        return Ok(Some(s.clone()));
    }
    if crate::secrets::keyring_available() {
        return crate::secrets::addon_secret_answer(crate::registry::CORE, &account(vault_id), FIELD).map_err(|_| "The keyring did not answer".to_string());
    }
    match crate::fsutil::read_to_string(dir.join(FILE)).map(Zeroizing::new) {
        Ok(text) => Ok(Some(Secret::new(text.trim()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("The key could not be read: {e}")),
    }
}

/// Forgets the code everywhere it may be (SYNC-224).
pub fn forget(vault_id: &str, dir: &Path) -> Result<(), String> {
    if let Some(m) = memory().as_mut() {
        m.remove(vault_id);
    }
    crate::secrets::clear_addon_secret(crate::registry::CORE, &account(vault_id), FIELD);
    match std::fs::remove_file(dir.join(FILE)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(format!("The key file could not be removed: {e}")),
        _ => Ok(()),
    }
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
