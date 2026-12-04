//! The files of the articles (ZAM-053, ZAM-054): saved in `<folder>/data/<YYYY>/<MM>/<number> <title> files/`
//! (the ticket's creation month, ZAM-050; the folder is named like the note, ADR-0058 §3) as `<article>-<attachment>-<name>`, never overwritten, not
//! downloaded twice, nothing over the cap, and a tiny signature logo that came before is not saved again.

use super::client::{Article, Attachment, Client, Error};
use super::note::Att;
use crate::addons::layout::{self, Month};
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

/// The files of one ticket.
pub(crate) struct Files<'a> {
    pub(crate) client: &'a Client,
    pub(crate) root: &'a Path,
    /// the vault folder of the ticket's files, `<folder>/data/<YYYY>/<MM>/<number> <title> files` ([`dir_of`])
    pub(crate) dir: &'a str,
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

/// The name of the saved file of an attachment: `<article>-<attachment>-<name>` (link-safe). A type that does not
/// open at once gets the harmless `.download` suffix (SEC-091).
fn file_name(article: u64, a: &Attachment) -> String {
    let name = if a.filename.trim().is_empty() { format!("file-{}", a.id) } else { a.filename.trim().to_string() };
    format!("{article}-{}-{}", a.id, safe_name(&crate::opener::remote_file_name(&name)))
}

/// The length in UTF-16 units (what Windows counts) of the longest file name the articles bring (ADDON-026).
pub(crate) fn longest_file(articles: &[Article]) -> usize {
    articles.iter().flat_map(|art| art.attachments.iter().map(|a| file_name(art.id, a).encode_utf16().count())).max().unwrap_or(0)
}

/// The folder of the files that the ticket `number` has in the data folder of `month` below `folder`, when one is
/// there: a name that starts with the number and ends with ` files` (the title between them is the note's; the
/// folder is found by the number, so it is still found when the person renamed the note).
pub(crate) fn find_dir(root: &Path, folder: &str, month: Month, number: &str) -> Option<String> {
    let number = crate::fsutil::portable_name(number, 40);
    let abs = root.join(layout::data_dir(Path::new(folder), month));
    let mut names: Vec<String> = std::fs::read_dir(abs).ok()?.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names.into_iter().find(|n| n.strip_prefix(number.as_str()).is_some_and(|rest| rest == " files" || (rest.starts_with(' ') && rest.ends_with(" files"))))
}

/// The folder of the files of a ticket below the vault root, and the same folder as a vault path:
/// `<folder>/data/<YYYY>/<MM>/<number> <title> files` (ZAM-053): the one that is there for the ticket
/// (found by its number), else the one named like the note `note_name`.
pub(crate) fn dir_of(root: &Path, folder: &str, month: Month, number: &str, note_name: &str) -> (PathBuf, String) {
    let source = Path::new(folder);
    let rel = match find_dir(root, folder, month, number) {
        Some(name) => layout::data_dir(source, month).join(name),
        None => layout::item_files_dir(source, month, note_name),
    };
    let rel = crate::vault::rel_to_string(&rel);
    (root.join(&rel), rel)
}

fn hash_of(bytes: &[u8]) -> String {
    crate::digest::sha256_hex(bytes)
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
    pub(crate) fn article(&self, ticket: u64, article: &Article, seen: &mut HashSet<String>) -> Result<Fetched, Error> {
        let (dir, rel_dir) = (self.root.join(self.dir), self.dir.to_string());
        let mut out = Fetched::default();
        for a in &article.attachments {
            let name = if a.filename.trim().is_empty() { format!("file-{}", a.id) } else { a.filename.trim().to_string() };
            if a.size > self.max_bytes {
                out.atts.push(Att::TooBig { id: a.id, name, size: a.size });
                out.too_big += 1;
                continue;
            }
            // a file that is there with its size is not downloaded again
            let file = file_name(article.id, a);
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
            // the same bytes anywhere in the vault are linked, not saved again (ZAM-121, IMP-102)
            let stored = crate::media::dedup::store(self.root, &bytes, || {
                let (path, file) = free_path(&dir, &file, bytes.len() as u64);
                if !path.exists() {
                    // the folders of the date and the ticket may not be links that lead out of the vault (SEC-047)
                    crate::vault::write_path(self.root, &dir)?;
                    std::fs::create_dir_all(&dir)?;
                    match crate::fsutil::create_new(&path, &bytes) {
                        Ok(()) => {
                            out.files += 1;
                            // marked as coming from the server, so the system asks before it runs anything (SEC-091)
                            let _ = crate::opener::mark_downloaded(&path, Some(self.client.base()));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                        Err(e) => return Err(e),
                    }
                }
                Ok(PathBuf::from(format!("{rel_dir}/{file}")))
            })
            .map_err(|e| Error::Setup(format!("could not write a file in {}: {e}", dir.display())))?;
            match stored {
                crate::media::dedup::Stored::New(rel) => out.atts.push(Att::Saved { id: a.id, rel: crate::vault::rel_to_string(&rel), name, image: is_image(a) }),
                crate::media::dedup::Stored::Reused(rel) => {
                    let link = crate::media::dedup::LinkStyle::of(self.root).link(&rel, &name, is_image(a) || crate::media::is_media(&rel), None);
                    out.atts.push(Att::Shared { id: a.id, name, link });
                }
            }
        }
        // the index is written once the files are (IMP-100)
        let _ = crate::media::dedup::flush(self.root);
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
