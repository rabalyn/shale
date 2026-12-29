//! The few file helpers the crate needs for its data folder (EXT-179): a private folder, an atomic write and random bytes. The helper writes
//! nothing outside the folder it was started in (the host made it and keeps it private, DATA-014).

use std::io;
use std::path::Path;

/// Make the folder (and its parents); on Unix its mode is 0700. On Windows the access list is the host's: it made the add-on's data folder.
pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Make every plain file of `dir` readable by its owner only (0600 on Unix); a link is left alone.
pub fn make_files_private(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                std::fs::set_permissions(entry.path(), std::fs::Permissions::from_mode(0o600))?;
            }
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

/// Write `bytes` to `path` so that the file appears whole or not at all, with mode 0600 on Unix: a temporary file next to it, synced, then a rename. This is
/// the file crate's function, the one implementation the program uses too (DATA-004, #1366): on any error the old file is untouched and no temporary file stays.
pub fn write_atomic_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    shale_fsio::write_atomic_private(path, bytes)
}

/// A whole file as UTF-8 text; a file that is not valid UTF-8 is an `InvalidData` error, and the error names the file.
pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    shale_fsio::read_to_string(path)
}

/// `n` random bytes from the system's generator. Fails only when the system has none.
pub fn random_bytes(n: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; n];
    getrandom::fill(&mut buf).map_err(|e| format!("no secure random numbers available: {e}"))?;
    Ok(buf)
}

/// Lower case hex digits of `bytes`.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_dir::TestDir;

    // spec: EXT-179
    #[test]
    fn ext_179_a_private_file_appears_whole_replaces_the_old_one_and_leaves_no_temporary_file() {
        let dir = TestDir::new("matrix-files");
        let folder = dir.path().join("a").join("b");
        ensure_private_dir(&folder).unwrap();
        let file = folder.join("x.json");
        write_atomic_private(&file, b"one").unwrap();
        write_atomic_private(&file, b"two").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "no temporary file stays");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    // spec: EXT-179
    #[test]
    fn ext_179_random_bytes_have_the_length_and_differ() {
        let (a, b) = (random_bytes(16).unwrap(), random_bytes(16).unwrap());
        assert_eq!((a.len(), b.len()), (16, 16));
        assert_ne!(a, b);
        assert_eq!(hex(&[0, 255, 16]), "00ff10");
    }
}

#[cfg(all(test, unix))]
mod private_tests {
    use super::make_files_private;
    use std::os::unix::fs::PermissionsExt;

    // spec: EXT-490
    #[test]
    fn ext_490_the_files_of_a_store_are_made_private_and_a_link_is_left_alone() {
        let dir = test_dir::TestDir::new("matrix-private");
        let (store, outside) = (dir.join("store"), dir.join("outside"));
        std::fs::create_dir_all(&store).unwrap();
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        for f in [store.join("matrix-sdk-crypto.sqlite3"), store.join("matrix-sdk-state.sqlite3-wal"), outside.clone()] {
            std::fs::write(&f, b"x").unwrap();
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        std::os::unix::fs::symlink(&outside, store.join("link")).unwrap();
        make_files_private(&store).unwrap();
        assert_eq!(mode(&store.join("matrix-sdk-crypto.sqlite3")), 0o600);
        assert_eq!(mode(&store.join("matrix-sdk-state.sqlite3-wal")), 0o600);
        assert_eq!(mode(&outside), 0o644, "what a link leads to is not touched");
    }
}
