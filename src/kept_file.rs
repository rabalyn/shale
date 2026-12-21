//! The few things every file that Shale keeps on this computer for later (outside a vault, never synced, readable by the user only) does the same way:
//! a bounded read, a private atomic write, a remove. The kept post (`social::draft_keep`, SOC-085) and the chat messages that could not leave
//! (`chat::undelivered`, CHAT-565) use it. What a file means, its version and what to say when it is damaged stay with its owner.

use std::io::Read;
use std::path::Path;

/// Read a file of at most `max` bytes: none when it is not there, an `InvalidData` error when it is bigger.
pub fn read_bounded(path: &Path, max: u64) -> std::io::Result<Option<Vec<u8>>> {
    let file = match crate::fsutil::open_read(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut bytes = vec![];
    file.take(max + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "too big"));
    }
    Ok(Some(bytes))
}

/// Write the file whole and atomically, in a folder only the user can enter and with a file only the user can read (the folder is made when it is missing).
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        crate::fsutil::ensure_private_dir(dir).map_err(|e| e.to_string())?;
    }
    crate::fsutil::write_atomic_private(path, bytes).map_err(|e| e.to_string())
}

/// Remove the file; one that is not there is fine.
pub fn remove_file(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SEC-102, DATA-004, CHAT-565, SOC-085
    #[test]
    fn a_kept_file_is_read_within_its_limit_written_whole_and_removed() {
        let dir = test_dir::TestDir::new("kept-file");
        let file = dir.path().join("a").join("kept.json");
        assert_eq!(read_bounded(&file, 10).unwrap(), None, "not there");
        write_private(&file, b"0123456789").unwrap();
        assert_eq!(read_bounded(&file, 10).unwrap().as_deref(), Some(&b"0123456789"[..]));
        assert_eq!(read_bounded(&file, 9).unwrap_err().kind(), std::io::ErrorKind::InvalidData, "one byte over the limit");
        write_private(&file, b"short").unwrap();
        assert_eq!(read_bounded(&file, 10).unwrap().as_deref(), Some(&b"short"[..]), "replaced whole");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(file.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        }
        remove_file(&file).unwrap();
        remove_file(&file).unwrap();
        assert!(!file.exists());
    }
}
