//! The spool folder (CLIP-004 to CLIP-006, CLIP-011): where a clip waits between the native host that wrote it
//! and the importer that reads it. It is in the data folder, never in a vault (CLIP-066).

#[cfg(test)]
use super::MAX_MESSAGE;
use super::{parse_message, Message, Reject};
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};

/// The most clips waiting in the spool; the next one is refused (CLIP-006).
pub const MAX_PENDING: usize = 100;

/// The spool folder (CLIP-005): `clips/` in Shale's data folder. The host and the importer both ask this
/// function; nothing else builds the path.
pub fn spool_dir() -> Option<PathBuf> {
    Some(crate::userdirs::data_dir()?.join("shale").join("clips"))
}

/// Why a clip was not stored, or a spool file is not trusted.
#[derive(Debug, PartialEq, Eq)]
pub enum SpoolError {
    /// The message is not a clip (CLIP-003).
    Rejected(Reject),
    /// The spool already holds [`MAX_PENDING`] clips (CLIP-006).
    Full,
    /// The spool folder or a spool file is not safe (CLIP-005, CLIP-011); the text says why.
    Unsafe(&'static str),
    Io(String),
}

impl std::fmt::Display for SpoolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpoolError::Rejected(r) => r.fmt(f),
            SpoolError::Full => write!(f, "spool full"),
            SpoolError::Unsafe(why) => write!(f, "the spool is not safe: {why}"),
            SpoolError::Io(e) => write!(f, "spool error: {e}"),
        }
    }
}

impl From<io::Error> for SpoolError {
    fn from(e: io::Error) -> Self {
        SpoolError::Io(e.to_string())
    }
}

#[cfg(unix)]
fn euid() -> u32 {
    // SAFETY: geteuid has no arguments and cannot fail.
    unsafe { libc::geteuid() }
}

/// What is wrong with the spool folder, if anything (CLIP-005): a link, not a folder, another owner, or
/// writable by group or others. `euid` is the user of this process.
#[cfg(unix)]
pub(super) fn dir_problem(meta: &Metadata, euid: u32) -> Option<&'static str> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    if meta.file_type().is_symlink() {
        Some("the folder is a symlink")
    } else if !meta.is_dir() {
        Some("it is not a folder")
    } else if meta.uid() != euid {
        Some("the folder is owned by another user")
    } else if meta.permissions().mode() & 0o022 != 0 {
        Some("the folder is writable by group or others")
    } else {
        None
    }
}

/// What is wrong with a spool file (CLIP-011): not a plain file, another owner, or readable or writable by
/// group or others (the host makes it 0600). The importer (#615) will be the caller.
#[cfg(all(test, unix))]
pub(super) fn file_problem(meta: &Metadata, euid: u32) -> Option<&'static str> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    if !meta.is_file() {
        Some("it is not a plain file")
    } else if meta.uid() != euid {
        Some("the file is owned by another user")
    } else if meta.permissions().mode() & 0o077 != 0 {
        Some("the file is accessible to group or others")
    } else {
        None
    }
}

/// On Windows the folder inherits the owner-only access list of the user's profile (DATA-014); what is
/// refused is a reparse point, a junction or a symlink that sends the clips somewhere else (CLIP-005).
#[cfg(windows)]
fn reparse_point(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(windows)]
fn dir_problem(meta: &Metadata) -> Option<&'static str> {
    if reparse_point(meta) {
        Some("the folder is a junction or symlink")
    } else if !meta.is_dir() {
        Some("it is not a folder")
    } else {
        None
    }
}

#[cfg(all(test, windows))]
fn file_problem(meta: &Metadata) -> Option<&'static str> {
    if reparse_point(meta) {
        Some("the file is a symlink")
    } else if !meta.is_file() {
        Some("it is not a plain file")
    } else {
        None
    }
}

fn check_dir_meta(meta: &Metadata) -> Result<(), SpoolError> {
    #[cfg(unix)]
    let problem = dir_problem(meta, euid());
    #[cfg(windows)]
    let problem = dir_problem(meta);
    problem.map_or(Ok(()), |why| Err(SpoolError::Unsafe(why)))
}

/// Make sure the spool folder exists and is safe: made with mode 0700 when missing, refused (not repaired)
/// when it is not the person's own (CLIP-005).
fn ensure_dir(dir: &Path) -> Result<(), SpoolError> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => check_dir_meta(&meta),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if let Some(parent) = dir.parent() {
                fs::create_dir_all(parent)?;
            }
            match crate::fsutil::create_private_dir_new(dir) {
                Ok(()) => Ok(()),
                // somebody made it in between: it counts only if it is safe
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => check_dir_meta(&fs::symlink_metadata(dir)?),
                Err(e) => Err(e.into()),
            }
        }
        Err(e) => Err(e.into()),
    }
}

/// How many clips wait in `dir` (files named `*.json`; the quarantine folder and temporary names do not count).
fn pending(dir: &Path) -> io::Result<usize> {
    let mut n = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.file_name().to_string_lossy().ends_with(".json") {
            n += 1;
        }
    }
    Ok(n)
}

/// A random name in the shape of a version 4 UUID.
fn uuid_name() -> String {
    let hex = crate::mail::compose::random_hex(16);
    let variant = char::from_digit(u32::from_str_radix(&hex[16..17], 16).unwrap_or(0) & 3 | 8, 16).unwrap_or('8');
    format!("{}-{}-4{}-{variant}{}-{}", &hex[0..8], &hex[8..12], &hex[13..16], &hex[17..20], &hex[20..32])
}

/// Check a message from the browser and keep it (CLIP-003, CLIP-004, CLIP-006). A `hello` is only answered:
/// `Ok(None)`. A clip or a `set_target` goes into the spool `dir` as `<uuid>.json`: the folder is made and
/// checked first, a full spool refuses, and the file is written as a temporary name with mode 0600 and renamed
/// into place, so a reader never sees half of it. Returns that file.
pub fn receive(dir: &Path, message: &[u8]) -> Result<Option<PathBuf>, SpoolError> {
    if parse_message(message).map_err(SpoolError::Rejected)? == Message::Hello {
        return Ok(None);
    }
    ensure_dir(dir)?;
    if pending(dir)? >= MAX_PENDING {
        return Err(SpoolError::Full);
    }
    let path = dir.join(format!("{}.json", uuid_name()));
    crate::fsutil::write_atomic_private(&path, message)?;
    Ok(Some(path))
}

/// Read a spool file the way the host checked it (CLIP-011): the file is the person's own and private, small
/// enough, and a clip or a `set_target` of the format (a `hello` is never stored, so it is no spool file). A file
/// that fails is the importer's to quarantine (CLIP-010). Only the importer (#615) will call it.
#[cfg(test)]
pub fn check_spool_file(path: &Path) -> Result<Message, SpoolError> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(unix)]
    let problem = file_problem(&meta, euid());
    #[cfg(windows)]
    let problem = file_problem(&meta);
    if let Some(why) = problem {
        return Err(SpoolError::Unsafe(why));
    }
    if meta.len() > MAX_MESSAGE as u64 {
        return Err(SpoolError::Rejected(Reject::TooLarge));
    }
    match parse_message(&crate::fsutil::read(path)?).map_err(SpoolError::Rejected)? {
        Message::Hello => Err(SpoolError::Rejected(Reject::Shape("a hello is no spool file".into()))),
        other => Ok(other),
    }
}
