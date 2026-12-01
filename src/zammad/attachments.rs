//! The files of the articles (ZAM-053, ZAM-054): saved in `<folder>/data/<YYYY>/<MM>/<number> files/`
//! (the ticket's creation month, ZAM-050) as `<article>-<attachment>-<name>`, never overwritten, not
//! downloaded twice, nothing over the cap, and a tiny signature logo that came before is not saved again.

use super::client::{Article, Attachment, Client, Error};
use super::note::Att;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// An inline image under this size whose bytes were seen before in the ticket is a repeated logo (ZAM-054).
pub(crate) const LOGO_MAX: u64 = 10_000;

/// The folder below the notes' folder that holds the files of the tickets (ZAM-053).
pub(crate) const DATA: &str = "data";

/// What the files of one article came to.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Fetched {
    pub(crate) atts: Vec<Att>,
    /// files written now
    pub(crate) files: u32,
    /// repeated logos left out
    pub(crate) logos: u32,
    /// files over the cap
    pub(crate) too_big: u32,
    /// the token may not read attachments (ZAM-008)
    pub(crate) lacked: bool,
}

/// The files of the tickets of one account in one folder of the vault.
pub(crate) struct Files<'a> {
    pub(crate) client: &'a Client,
    pub(crate) root: &'a Path,
    /// the vault folder of the notes (`Zammad-Tickets`)
    pub(crate) folder: &'a str,
    /// the ticket's creation month, `2026/11` (ZAM-050); empty when the ticket has no creation time
    pub(crate) month: &'a str,
    pub(crate) max_bytes: u64,
}

fn is_image(a: &Attachment) -> bool {
    let ext = a.filename.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    a.mime.starts_with("image/") || matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg")
}

/// A file name that works on every system and holds no path.
fn safe_name(name: &str) -> String {
    let n = crate::fsutil::portable_name(name.trim(), 90);
    if n.is_empty() {
        "file".into()
    } else {
        n
    }
}

/// The folder of the files of a ticket, below the vault root, and the same folder as a vault path:
/// `<folder>/data/<YYYY>/<MM>/<number> files` (ZAM-053), `month` being `2026/11` or empty.
pub(crate) fn dir_of(root: &Path, folder: &str, month: &str, number: &str) -> (PathBuf, String) {
    let name = format!("{} files", crate::fsutil::portable_name(number, 40));
    let rel = if month.is_empty() { format!("{folder}/{DATA}/{name}") } else { format!("{folder}/{DATA}/{month}/{name}") };
    (root.join(&rel), rel)
}

fn hash_of(bytes: &[u8]) -> String {
    crate::pdf::tex::archive::sha256_hex(bytes)
}

/// The hashes of the small images the ticket's folder holds already: the logos an earlier article brought.
pub(crate) fn logos_seen(dir: &Path) -> HashSet<String> {
    let mut seen = HashSet::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return seen };
    for e in entries.flatten() {
        let small = e.metadata().is_ok_and(|m| m.is_file() && m.len() < LOGO_MAX);
        if small {
            if let Ok(bytes) = crate::fsutil::read(e.path()) {
                seen.insert(hash_of(&bytes));
            }
        }
    }
    seen
}

impl Files<'_> {
    /// Save the files of an article. A repeated logo is left out (`seen` holds the hashes of the
    /// logos of the ticket, and grows); a file over the cap is not downloaded.
    pub(crate) fn article(&self, ticket: u64, number: &str, article: &Article, seen: &mut HashSet<String>) -> Result<Fetched, Error> {
        let (dir, rel_dir) = dir_of(self.root, self.folder, self.month, number);
        let mut out = Fetched::default();
        for a in &article.attachments {
            let name = if a.filename.trim().is_empty() { format!("file-{}", a.id) } else { a.filename.trim().to_string() };
            if a.size > self.max_bytes {
                out.atts.push(Att::TooBig { id: a.id, name, size: a.size });
                out.too_big += 1;
                continue;
            }
            // a file that is there with its size is not downloaded again
            let file = format!("{}-{}-{}", article.id, a.id, safe_name(&name));
            if std::fs::metadata(dir.join(&file)).is_ok_and(|m| m.len() == a.size) {
                out.atts.push(Att::Saved { id: a.id, rel: format!("{rel_dir}/{file}"), name, image: is_image(a) });
                continue;
            }
            let bytes = match self.client.attachment(ticket, article.id, a.id, self.max_bytes) {
                Ok(b) => b,
                // (the client makes 403 and 404 of a download one answer: not readable, findings §4)
                Err(Error::Removed) => {
                    out.lacked = true;
                    continue;
                }
                Err(e) => return Err(e),
            };
            let small_inline = a.inline && is_image(a) && (bytes.len() as u64) < LOGO_MAX;
            if small_inline && !seen.insert(hash_of(&bytes)) {
                out.logos += 1;
                continue;
            }
            let (path, file) = free_path(&dir, &file, bytes.len() as u64);
            if !path.exists() {
                std::fs::create_dir_all(&dir).map_err(|e| Error::Setup(format!("could not make {}: {e}", dir.display())))?;
                match crate::fsutil::create_new(&path, &bytes) {
                    Ok(()) => out.files += 1,
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(Error::Setup(format!("could not write {}: {e}", path.display()))),
                }
            }
            out.atts.push(Att::Saved { id: a.id, rel: format!("{rel_dir}/{file}"), name, image: is_image(a) });
        }
        Ok(out)
    }
}

/// The path for a file: the name itself, or the same file (same size) that is there, or a numbered
/// name when another file holds it (never overwritten, DATA-013).
fn free_path(dir: &Path, file: &str, size: u64) -> (PathBuf, String) {
    let first = dir.join(file);
    match std::fs::metadata(&first) {
        Err(_) => return (first, file.to_string()),
        Ok(m) if m.len() == size => return (first, file.to_string()),
        Ok(_) => {}
    }
    let (stem, ext) = match file.rfind('.') {
        Some(i) if i > 0 => (&file[..i], &file[i..]),
        _ => (file, ""),
    };
    for n in 2.. {
        let name = format!("{stem}-{n}{ext}");
        let p = dir.join(&name);
        match std::fs::metadata(&p) {
            Err(_) => return (p, name),
            Ok(m) if m.len() == size => return (p, name),
            Ok(_) => {}
        }
    }
    unreachable!("the numbers do not run out")
}

#[cfg(test)]
#[path = "attachments_tests.rs"]
mod tests;
