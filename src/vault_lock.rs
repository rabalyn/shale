//! The vault lock (CLI-013): a lock file per vault in the device-local data folder, outside the
//! synced tree (NET-004). The window holds it shared while the vault is open; sync, import and
//! vault fixes take it exclusive, in the window and headless alike, so a sync from cron never
//! runs under an open window and a window never opens a vault in the middle of a sync.

use crate::busy::Cancel;
use crate::fsutil::FileLock;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How often a waiting caller looks at the lock again.
const POLL: Duration = Duration::from_millis(100);

/// A lock on one vault, held as long as the value lives (the system gives it up when the process
/// ends, also after a crash).
pub struct VaultLock {
    file: FileLock,
}

/// The lock file of `vault`: named after a hash of the folder, in `<data folder>/locks`.
pub fn lock_path(data_dir: &Path, vault: &Path) -> PathBuf {
    let vault = std::fs::canonicalize(vault).unwrap_or_else(|_| vault.to_path_buf());
    data_dir.join("locks").join(format!("{:016x}.lock", crate::instance::socket::name_hash(&vault.to_string_lossy())))
}

impl VaultLock {
    /// Take the lock of `vault`, `shared` (many may hold it) or exclusive. `Ok(None)`: it is held
    /// the other way, and `keep_waiting` (asked every 100 ms while it is held; `None` asks never)
    /// said to stop.
    pub fn acquire(data_dir: &Path, vault: &Path, shared: bool, keep_waiting: Option<&dyn Fn() -> bool>) -> io::Result<Option<VaultLock>> {
        let path = lock_path(data_dir, vault);
        loop {
            if let Some(file) = crate::fsutil::try_lock_file_as(&path, shared)? {
                return Ok(Some(VaultLock { file }));
            }
            if !keep_waiting.is_some_and(|keep| keep()) {
                return Ok(None);
            }
            std::thread::sleep(POLL);
        }
    }

    /// [`acquire`](Self::acquire) that waits until the lock is free or `cancel` is set.
    pub fn acquire_until_cancelled(data_dir: &Path, vault: &Path, shared: bool, cancel: &Cancel) -> io::Result<Option<VaultLock>> {
        VaultLock::acquire(data_dir, vault, shared, Some(&|| !cancel.is_cancelled()))
    }

    /// Another handle on the same lock, for a job that converts it on another thread: it is one
    /// lock (`flock` belongs to the open file), released when the last handle is dropped.
    pub fn handle(&self) -> io::Result<VaultLock> {
        Ok(VaultLock { file: self.file.handle() })
    }

    /// Hold the lock exclusive (`shared` false) or shared, without a second open of the file: a
    /// window that syncs converts its own lock, because another open would conflict with it even
    /// inside one process. `Ok(false)`: another holder is in the way, and the old kind is held
    /// again.
    pub fn convert(&self, shared: bool) -> io::Result<bool> {
        crate::fsutil::convert_lock(&self.file, shared)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs(tag: &str) -> (test_dir::TestDir, PathBuf) {
        let d = test_dir::TestDir::new(&format!("vault-lock-{tag}"));
        let vault = d.join("vault");
        std::fs::create_dir_all(&vault).unwrap();
        (d, vault)
    }

    // spec: CLI-013
    #[test]
    fn cli_013_the_name_of_the_lock_file_is_the_same_in_every_version() {
        // an older and a newer Shale must take the same lock: a folder that does not exist is named as it is written, on every system
        let path = lock_path(Path::new("data"), Path::new("/shale-lock-name-test/vault"));
        assert_eq!(path, Path::new("data").join("locks").join("c13031b4237edddd.lock"));
    }

    // spec: CLI-013
    #[test]
    fn cli_013_many_hold_it_shared_and_an_exclusive_one_waits_for_all_of_them() {
        let (d, vault) = dirs("shared");
        let a = VaultLock::acquire(&d, &vault, true, None).unwrap().expect("the first shared lock");
        let b = VaultLock::acquire(&d, &vault, true, None).unwrap().expect("a second one together with it");
        assert!(VaultLock::acquire(&d, &vault, false, None).unwrap().is_none(), "no exclusive lock while shared ones are held");
        drop(a);
        assert!(VaultLock::acquire(&d, &vault, false, None).unwrap().is_none(), "one is left");
        drop(b);
        let held = crate::fsutil::eventually(|| VaultLock::acquire(&d, &vault, false, None).unwrap().is_some());
        assert!(held, "free when all are gone");
    }

    // spec: CLI-013
    #[test]
    fn cli_013_an_exclusive_lock_keeps_shared_ones_out_and_two_vaults_do_not_disturb_each_other() {
        let (d, vault) = dirs("exclusive");
        let other = d.join("other");
        std::fs::create_dir_all(&other).unwrap();
        let ex = VaultLock::acquire(&d, &vault, false, None).unwrap().unwrap();
        assert!(VaultLock::acquire(&d, &vault, true, None).unwrap().is_none());
        assert!(VaultLock::acquire(&d, &other, false, None).unwrap().is_some(), "another vault is another lock");
        assert!(lock_path(&d, &vault).starts_with(d.join("locks")), "in the data folder, not in the vault");
        assert!(std::fs::read_dir(&vault).unwrap().next().is_none(), "nothing in the vault");
        drop(ex);
    }

    // spec: CLI-013
    #[test]
    fn cli_013_a_holder_converts_its_own_lock_without_a_second_open() {
        let (d, vault) = dirs("convert");
        let mine = VaultLock::acquire(&d, &vault, true, None).unwrap().unwrap();
        // a second open of the file would conflict with the first, also in this one process
        assert!(VaultLock::acquire(&d, &vault, false, None).unwrap().is_none());
        assert!(mine.convert(false).unwrap(), "shared to exclusive");
        assert!(VaultLock::acquire(&d, &vault, true, None).unwrap().is_none(), "others are out while it syncs");
        // the job on its own thread converts back through a handle
        let job = mine.handle().unwrap();
        std::thread::spawn(move || assert!(job.convert(true).unwrap())).join().unwrap();
        assert!(VaultLock::acquire(&d, &vault, true, None).unwrap().is_some(), "shared again");
        assert!(VaultLock::acquire(&d, &vault, false, None).unwrap().is_none(), "and no exclusive one beside it");
    }

    // spec: CLI-013
    #[test]
    fn cli_013_a_conversion_that_a_second_holder_blocks_says_so_and_keeps_the_old_kind() {
        let (d, vault) = dirs("blocked");
        let mine = VaultLock::acquire(&d, &vault, true, None).unwrap().unwrap();
        // another process' open file description: a lock taken on a second open
        let other = VaultLock::acquire(&d, &vault, true, None).unwrap().unwrap();
        assert!(!mine.convert(false).unwrap(), "not while another holds it shared");
        assert!(VaultLock::acquire(&d, &vault, false, None).unwrap().is_none(), "the shared lock is still held");
        drop(other);
    }

    // spec: CLI-013
    #[test]
    fn cli_013_a_waiting_caller_gets_the_lock_when_it_is_free_and_none_when_it_is_told_to_stop() {
        let (d, vault) = dirs("wait");
        let held = VaultLock::acquire(&d, &vault, false, None).unwrap().unwrap();
        // told to stop at once
        assert!(VaultLock::acquire(&d, &vault, true, Some(&|| false)).unwrap().is_none());
        // cancelled while waiting
        let cancel = Cancel::default();
        let c2 = cancel.clone();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            c2.cancel();
        });
        assert!(VaultLock::acquire_until_cancelled(&d, &vault, true, &cancel).unwrap().is_none());
        stopper.join().unwrap();
        // freed while waiting
        let (d2, v2) = (d.path().to_path_buf(), vault.clone());
        let waiter = std::thread::spawn(move || VaultLock::acquire_until_cancelled(&d2, &v2, true, &Cancel::default()).unwrap().is_some());
        std::thread::sleep(Duration::from_millis(250));
        drop(held);
        assert!(waiter.join().unwrap());
    }
}
