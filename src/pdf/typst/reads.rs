//! The files the Typst export puts into its compile (SEC-087): the pictures of the vault, the pictures from the web that the export
//! fetched itself, and nothing else. The compile has no file system of its own (`compile.rs`), so what is read here is all it can
//! ever load, by name or by `read`.

use crate::busy::Cancel;
use crate::fsutil;
use crate::limits;
use std::path::{Path, PathBuf};

/// Where the export may read from: the vault folder, and the `file://` addresses of the pictures it downloaded (`web_images::Included::files`);
/// and the cancel of the export, which ends the wait for the compile (SEC-089).
pub struct Reads<'a> {
    pub root: &'a Path,
    pub web: &'a [String],
    pub cancel: Option<&'a Cancel>,
    /// The paper colour of the person note a wiki link points to, for the colour of the link (PPL-019, PPL-020); none: no link is coloured.
    pub people: Option<super::writer::People<'a>>,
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
pub fn web_picture(uri: &str, allowed: &[String]) -> Result<Vec<u8>, String> {
    if !allowed.iter().any(|a| a == uri) {
        return Err("it is not a picture this export fetched".into());
    }
    let path: PathBuf = crate::media::file_uri_path(uri).ok_or_else(|| "it is not a local file".to_string())?;
    let bytes = read(&path)?;
    if is_pdf_or_svg(uri, &bytes) {
        return Err("PDF and SVG pictures from outside the vault are not printed by this engine".into());
    }
    Ok(bytes)
}

/// A regular file (never a device or a pipe), read with the cap [`limits::MAX_TYPST_PICTURE_BYTES`].
pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    if !path.is_file() {
        return Err("it is not a file".into());
    }
    limits::read_capped(path, limits::MAX_TYPST_PICTURE_BYTES).map_err(|e| e.to_string())
}

/// A PDF, an SVG or a gzip file (an SVGZ), by name and by what the file starts with.
fn is_pdf_or_svg(name: &str, bytes: &[u8]) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).to_ascii_lowercase();
    matches!(ext.as_str(), "pdf" | "svg" | "svgz") || bytes.starts_with(b"%PDF") || bytes.starts_with(&[0x1f, 0x8b]) || head.contains("<svg")
}
