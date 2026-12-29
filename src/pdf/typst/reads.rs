//! The files the Typst export puts into its compile (SEC-087): the pictures of the vault, the pictures from the web that the export
//! fetched itself, and nothing else. The compile has no file system of its own: the engine add-on reads the one input folder of the run
//! (`compile.rs`), so what is chosen here is all it can ever load, by name.

use super::compile::Slot;
use crate::busy::Cancel;
use crate::fsutil;
use crate::limits;
use crate::vault::Vault;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Where the export may read from: the vault folder, and the `file://` addresses of the pictures it downloaded (`web_images::Included::files`);
/// the cancel of the export, which ends the wait for the compile (SEC-089), and the ticket of the engine add-on that compiles it (EXT-221).
pub struct Reads<'a> {
    pub root: &'a Path,
    pub web: &'a [String],
    pub cancel: Option<&'a Cancel>,
    pub engine: Option<&'a Slot>,
    /// The vault and the note (its vault path) the pictures are looked up for (`picture_abs`); none: next to the note's folder only.
    pub vault: Option<(&'a Vault, &'a Path)>,
    /// The paper colour of the person note a wiki link points to, for the colour of the link (PPL-019, PPL-020); none: no link is coloured.
    pub people: Option<super::writer::People<'a>>,
}

/// The file a picture `target` of the note `rel` names, as the book export and the single note export both look it up (PDF-050): the
/// way the links of the note are resolved (a name anywhere in the vault, a path from its root or from the note's folder), else the path
/// from the note's own folder. None when the note has no folder to try. Nothing is opened: [`vault_file`] vets the result.
pub fn picture_abs(vault: &Vault, rel: Option<&Path>, target: &str) -> Option<PathBuf> {
    vault.resolve(target, rel).map(|r| vault.abs(&r)).or_else(|| rel.and_then(|r| vault.abs(r).parent().map(|p| p.join(target))))
}

/// The file `abs` of the vault `root` as its canonical path, when it is inside the vault and no link on the way leads out of it. Nothing is
/// opened. The error says why not, for a warning.
pub fn vault_file(root: &Path, abs: &Path) -> Result<PathBuf, String> {
    let (canon_root, canon) = (std::fs::canonicalize(root), std::fs::canonicalize(abs));
    let canon = match (canon_root, canon) {
        (Ok(r), Ok(p)) if p.starts_with(&r) => p,
        (Ok(_), Ok(_)) => return Err("it is not a file of the vault".into()),
        (_, Err(e)) => return Err(e.to_string()),
        (Err(e), _) => return Err(e.to_string()),
    };
    if fsutil::ensure_no_links(root, abs).is_err() {
        return Err("it is behind a link".into());
    }
    Ok(canon)
}

/// A picture that the export fetched from the web, by its `file://` address: only an address in `allowed`, a regular file (never a
/// device or a pipe), no larger than the cap, and neither a PDF nor an SVG: Typst's own readers for those lack the limits of Shale's.
/// The file itself goes into the compile (a hard link, EXT-223), so this gives its path.
pub fn web_picture(uri: &str, allowed: &[String]) -> Result<PathBuf, String> {
    if !allowed.iter().any(|a| a == uri) {
        return Err("it is not a picture this export fetched".into());
    }
    let path: PathBuf = crate::media::file_uri_path(uri).ok_or_else(|| "it is not a local file".to_string())?;
    picture(&path)?;
    let mut head = Vec::new();
    fsutil::open_read(&path).map_err(|e| e.to_string())?.take(HEAD).read_to_end(&mut head).map_err(|e| e.to_string())?;
    if is_pdf_or_svg(uri, &head) {
        return Err("PDF and SVG pictures from outside the vault are not printed by this engine".into());
    }
    Ok(path)
}

/// How much of a file is looked at to tell a PDF or an SVG from a picture.
const HEAD: u64 = 2048;

/// A regular file (never a device or a pipe) of at most the cap [`limits::MAX_TYPST_PICTURE_BYTES`]: nothing is read, the compile gets the file itself.
pub fn picture(path: &Path) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("it is not a file".into());
    }
    if meta.len() > limits::MAX_TYPST_PICTURE_BYTES {
        return Err(format!("it is larger than {} MB", limits::MAX_TYPST_PICTURE_BYTES >> 20));
    }
    Ok(())
}

/// A PDF, an SVG or a gzip file (an SVGZ), by name and by what the file starts with.
fn is_pdf_or_svg(name: &str, bytes: &[u8]) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(HEAD as usize)]).to_ascii_lowercase();
    matches!(ext.as_str(), "pdf" | "svg" | "svgz") || bytes.starts_with(b"%PDF") || bytes.starts_with(&[0x1f, 0x8b]) || head.contains("<svg")
}
