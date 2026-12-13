//! The few file helpers the crate needs for its data folder (EXT-179): a private folder, an atomic write and random bytes. The helper writes
//! nothing outside the folder it was started in (the host made it and keeps it private, DATA-014).

use std::io::{self, Write};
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

/// Write `bytes` to `path` so that the file appears whole or not at all, with mode 0600 on Unix: a temporary file next to it, then a rename.
pub fn write_atomic_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the file has no name"))?;
    let temp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let written = options.open(&temp).and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()));
    match written.and_then(|()| std::fs::rename(&temp, path)) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&temp);
            Err(e)
        }
    }
}

/// A whole file as UTF-8 text; a file that is not valid UTF-8 is an `InvalidData` error.
pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    std::fs::read_to_string(path)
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
