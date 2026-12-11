//! The input of an importer (EXT-145, IMP-089, SEC-062): the folder or the archive the person chose is hostile input, and the host checks it
//! before the helper is started. An **archive** is unpacked by the one checked reader of the program (`unpack.rs`: no name that climbs out,
//! none absolute, no link, device or other special file, no name twice, the size limits below) into a private temporary folder, which is
//! removed at the end of the run, also after an error. A **folder** is walked without following a link and refused when it holds a link
//! or a special file, is itself a link, or is more than [`MAX_DEPTH`] folders deep. A refusal refuses the whole input and nothing is written.

use crate::unpack::{self as archive, Limits};
use shale_source_protocol::{ArchiveKind, ImporterDecl};
use std::path::{Path, PathBuf};

/// The most bytes of an archive that are read, packed (IMP-089).
pub const MAX_ARCHIVE: u64 = 1 << 30;
/// What an archive may unpack to (IMP-089).
pub const LIMITS: Limits = Limits { total: 1 << 30, file: 100 << 20, entries: 100_000 };
/// The deepest folder of a walk (IMP-089).
pub const MAX_DEPTH: usize = 40;

/// The input as the helper gets it: a folder that was checked, and the name of what the person chose.
#[derive(Debug)]
pub struct Prepared {
    /// the folder the helper may read, read-only
    pub dir: PathBuf,
    /// the file or folder name of what the person chose (a name, never a path)
    pub name: String,
    /// the unpacked archive: removed when this is dropped
    _unpacked: Option<Unpacked>,
}

#[derive(Debug)]
struct Unpacked(PathBuf);

impl Drop for Unpacked {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        // the private folder above it goes too when no other import uses it (it fails when it is not empty)
        if let Some(base) = self.0.parent() {
            let _ = std::fs::remove_dir(base);
        }
    }
}

/// Check what the person chose, and unpack an archive below `temp` (the folder for private temporary folders, `userdirs::temp_dir()`).
pub fn prepare(source: &Path, decl: &ImporterDecl, temp: &Path) -> Result<Prepared, String> {
    let meta = std::fs::symlink_metadata(source).map_err(|e| format!("{} cannot be read ({e})", source.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("{} is a link: refused (name the folder or the file itself)", source.display()));
    }
    let name = source.file_name().and_then(|n| n.to_str()).unwrap_or("the source").to_string();
    if meta.is_dir() {
        if !decl.input.takes_folder() {
            return Err(format!("{name} is a folder, and this importer takes an archive ({})", kinds(&decl.archive)));
        }
        let mut count = 0;
        check_tree(source, 0, &mut count)?;
        return Ok(Prepared { dir: source.to_path_buf(), name, _unpacked: None });
    }
    if !meta.is_file() {
        return Err(format!("{} is neither a folder nor a file", source.display()));
    }
    if !decl.input.takes_archive() {
        return Err(format!("{name} is a file, and this importer takes a folder"));
    }
    let lower = name.to_lowercase();
    if !decl.archive.iter().any(|k| lower.ends_with(k.suffix())) {
        return Err(format!("{name} is not an archive this importer takes ({})", kinds(&decl.archive)));
    }
    let bytes = crate::limits::read_capped(source, MAX_ARCHIVE).map_err(|e| format!("{} cannot be read ({e})", source.display()))?;
    // the reader of the program also takes a zip, which no importer declares
    if bytes.starts_with(b"PK") {
        return Err(format!("{name} is a zip file, which this importer does not take ({})", kinds(&decl.archive)));
    }
    let base = crate::fsutil::private_temp_root_in(temp, "shale-importer").map_err(|e| format!("no private temporary folder ({e})"))?;
    let dest = unique_folder(&base)?;
    let guard = Unpacked(dest.clone());
    archive::extract_with(&bytes, &dest, LIMITS)?;
    drop(bytes);
    Ok(Prepared { dir: dest, name, _unpacked: Some(guard) })
}

/// "tar, tar.gz, tgz" for a message.
fn kinds(list: &[ArchiveKind]) -> String {
    list.iter().map(|k| k.suffix().trim_start_matches('.')).collect::<Vec<_>>().join(", ")
}

fn unique_folder(base: &Path) -> Result<PathBuf, String> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for _ in 0..1000 {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let dir = base.join(format!("unpack-{nanos}-{n}"));
        if std::fs::create_dir(&dir).is_ok() {
            return Ok(dir);
        }
    }
    Err("no free temporary folder".into())
}

/// Walk `dir`: a link, a device or any other thing that is not a file or a folder is an error, and so are folders deeper than [`MAX_DEPTH`]
/// and more than [`LIMITS`]`.entries` entries.
fn check_tree(dir: &Path, depth: usize, count: &mut usize) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(format!("{} is nested more than {MAX_DEPTH} folders deep: refused", dir.display()));
    }
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{} cannot be read ({e})", dir.display()))?;
    for entry in entries.flatten() {
        *count += 1;
        if *count > LIMITS.entries {
            return Err(format!("{} holds more than {} files and folders: refused", dir.display(), LIMITS.entries));
        }
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("{} cannot be read ({e})", path.display()))?;
        if meta.is_dir() {
            check_tree(&path, depth + 1, count)?;
        } else if !meta.is_file() {
            return Err(format!("{} is a link or a special file: refused", path.display()));
        }
    }
    Ok(())
}
