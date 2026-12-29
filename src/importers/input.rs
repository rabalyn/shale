//! The input of an importer (EXT-145, IMP-089, SEC-062): the folder or the archive the person chose is hostile input, and the host checks it
//! before the helper is started. An **archive** is unpacked by the one checked reader of the program (`unpack.rs`: no name that climbs out,
//! none absolute, no link, device or other special file, no name twice, the size limits below) into a private temporary folder, which is
//! removed at the end of the run, also after an error. A **folder** is walked without following a link and refused when it holds a link
//! or a special file, is itself a link, or is more than [`MAX_DEPTH`] folders deep. A refusal refuses the whole input and nothing is written.
//!
//! An importer that declares what it reads (`ImporterDecl::reads`) gets a narrower check (#1234): only those parts are walked, a link or a
//! special file anywhere else is not looked at, and one inside them is left out instead of refusing the input (a link is never
//! followed): the importer finds it in a folder and says it itself, and for an archive the host lists it for the importer
//! ([`Prepared::left_out`]), because it makes no link of it. A device, a pipe, a name that climbs out of the archive and the other
//! rules of the archive reader still refuse the whole archive.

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
    /// links of an archive that lie in what the importer reads and were left out, as `/`-separated paths below `dir` (a folder: none,
    /// the importer sees its links itself)
    pub left_out: Vec<String>,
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
        let reads = Reads::of(decl, source);
        check_tree(source, &mut Vec::new(), &mut count, reads.as_ref())?;
        return Ok(Prepared { dir: source.to_path_buf(), name, left_out: Vec::new(), _unpacked: None });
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
    let left_out = if decl.reads.is_empty() {
        archive::extract_with(&bytes, &dest, LIMITS)?;
        Vec::new()
    } else {
        let links = archive::extract_skipping_links(&bytes, &dest, LIMITS)?;
        let reads = Reads::of(decl, &dest);
        links.iter().map(|l| l.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>()).filter(|rel| reads.as_ref().is_some_and(|r| r.touches(rel, false))).map(|rel| rel.join("/")).collect()
    };
    drop(bytes);
    Ok(Prepared { dir: dest, name, left_out, _unpacked: Some(guard) })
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

/// The parts of the input an importer reads (`ImporterDecl::reads`), matched at the root and below the one top folder that holds them
/// (a tar of the whole DokuWiki folder has one).
struct Reads {
    parts: Vec<Vec<String>>,
    top: Option<String>,
}

impl Reads {
    /// `None` when the importer declares nothing: all of the input is checked then.
    fn of(decl: &ImporterDecl, root: &Path) -> Option<Reads> {
        if decl.reads.is_empty() {
            return None;
        }
        let parts: Vec<Vec<String>> = decl.reads.iter().map(|r| r.split('/').map(String::from).collect()).collect();
        let holds = |dir: &Path| parts.iter().any(|p| std::fs::symlink_metadata(dir.join(&p[0])).is_ok());
        let top = if holds(root) {
            None
        } else {
            let mut tops: Vec<(String, PathBuf)> = std::fs::read_dir(root).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect();
            tops.sort();
            tops.into_iter().find(|(_, path)| holds(path)).map(|(name, _)| name)
        };
        Some(Reads { parts, top })
    }

    /// Whether `rel` (the names of a path below the input) is one of the parts that are read, below one, or on the way to one. A link
    /// or a special file for which this is false is not looked at.
    fn touches(&self, rel: &[String], is_dir: bool) -> bool {
        let at = |rest: &[String]| self.parts.iter().any(|p| p.iter().zip(rest).all(|(a, b)| a == b));
        at(rel) || self.top.as_ref().is_some_and(|t| rel.first() == Some(t) && (rel.len() > 1 || is_dir) && at(&rel[1..]))
    }
}

/// Walk `dir` (`rel`: its names below the input): a link, a device or any other thing that is not a file or a folder is an error, and so
/// are folders deeper than [`MAX_DEPTH`] and more than [`LIMITS`]`.entries` entries. With `reads`, only what is read is walked, and a
/// link or special file in it is left alone (the importer says it) instead of being an error.
fn check_tree(dir: &Path, rel: &mut Vec<String>, count: &mut usize, reads: Option<&Reads>) -> Result<(), String> {
    if rel.len() > MAX_DEPTH {
        return Err(format!("{} is nested more than {MAX_DEPTH} folders deep: refused", dir.display()));
    }
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{} cannot be read ({e})", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("{} cannot be read ({e})", path.display()))?;
        rel.push(entry.file_name().to_string_lossy().into_owned());
        let wanted = reads.is_none_or(|r| r.touches(rel, meta.is_dir()));
        if wanted {
            *count += 1;
            if *count > LIMITS.entries {
                return Err(format!("{} holds more than {} files and folders: refused", dir.display(), LIMITS.entries));
            }
            if meta.is_dir() {
                check_tree(&path, rel, count, reads)?;
            } else if !meta.is_file() && reads.is_none() {
                return Err(format!("{} is a link or a special file: refused", path.display()));
            }
        }
        rel.pop();
    }
    Ok(())
}
