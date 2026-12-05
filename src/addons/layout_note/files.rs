//! The lazy files of a layout proposal (EXT-101, ADR-0063, ZAM-053, ZAM-054, ZAM-121): a file in a proposal is a request
//! that the host runs only when its section is new or changed. The answer is a blob in the host's spool (never a file in a
//! message); the host writes it below `<account folder>/data/<YYYY>/<MM>/<note name> files/` under the entry's name,
//! link-safe and never overwritten, links a file the vault holds already instead of storing it again (media dedup,
//! IMP-102, IMP-103, ZAM-121), and leaves out a small file that repeats an earlier one of the item when the entry says so
//! (`skip_repeat_below`, the signature logo of ZAM-054).

use super::section::{not_downloaded, Resolved};
use shale_source_protocol::{HttpRequest, LayoutProposal};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Runs the request of a file through the account's `http/request` with `to_blob` and hands over the bytes of the blob
/// (the host's spool drops the blob when it was taken, EXT-101).
pub trait Fetch: Send + Sync {
    /// `Ok(None)`: the source does not give the file (not allowed, gone: ZAM-008); `Err`: the request failed, so the note
    /// is not written now and the next run tries again. A body over `max_bytes` is an error.
    fn fetch(&self, request: &HttpRequest, max_bytes: u64) -> Result<Option<Vec<u8>>, String>;
}

/// Where and how the files of one item are written.
pub struct Target<'a> {
    /// The vault's folder.
    pub root: &'a Path,
    /// The item's files folder, absolute and as a vault path (`find::files_dir`).
    pub dir: &'a Path,
    pub rel_dir: &'a str,
    /// The account's cap per file, in bytes.
    pub max_bytes: u64,
}

/// What the files came to.
#[derive(Debug, Default)]
pub struct Done {
    pub resolved: Resolved,
    /// Repeated logos that were left out (`files_skipped` of the result).
    pub skipped: u32,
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

/// The length in UTF-16 units (what Windows counts) of the longest file name a proposal brings (ADDON-026).
pub fn longest_file(proposal: &LayoutProposal) -> usize {
    proposal.files.iter().map(|f| safe_name(&f.name).encode_utf16().count()).max().unwrap_or(0)
}

fn hash_of(bytes: &[u8]) -> String {
    crate::digest::sha256_hex(bytes)
}

/// The hashes of the small files the item's folder holds already (the logos an earlier section brought).
fn seen_in(dir: &Path, below: u64) -> HashSet<String> {
    let mut seen = HashSet::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return seen };
    for e in entries.flatten() {
        if e.metadata().is_ok_and(|m| m.is_file() && m.len() < below) {
            if let Ok(bytes) = crate::fsutil::read(e.path()) {
                seen.insert(hash_of(&bytes));
            }
        }
    }
    seen
}

/// The path for a file: the name itself, or the file of the same bytes that is there, or a numbered name when another
/// file holds it (never overwritten, DATA-013).
fn free_path(dir: &Path, file: &str, bytes: &[u8]) -> (PathBuf, String) {
    let same = |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.len() == bytes.len() as u64) && crate::fsutil::read(p).is_ok_and(|b| b == bytes);
    let first = dir.join(file);
    if !first.exists() || same(&first) {
        return (first, file.to_string());
    }
    let (stem, ext) = match file.rfind('.') {
        Some(i) if i > 0 => (&file[..i], &file[i..]),
        _ => (file, ""),
    };
    for n in 2.. {
        let name = format!("{stem}-{n}{ext}");
        let p = dir.join(&name);
        if !p.exists() || same(&p) {
            return (p, name);
        }
    }
    unreachable!("the numbers do not run out")
}

/// Run the file requests of the sections `sections` (the ids that are new or changed, EXT-097 c) and write what they give.
/// The files of any other section are not looked at again.
pub fn run(fetch: Option<&dyn Fetch>, t: &Target, proposal: &LayoutProposal, sections: &[String]) -> Result<Done, String> {
    let mut done = Done::default();
    let below = proposal.files.iter().filter(|f| sections.contains(&f.section)).filter_map(|f| f.skip_repeat_below).max().unwrap_or(0);
    let mut seen = if below > 0 { seen_in(t.dir, below) } else { HashSet::new() };
    let style = crate::media::dedup::LinkStyle::of(t.root);
    for f in proposal.files.iter().filter(|f| sections.contains(&f.section)) {
        let name = f.name.trim().to_string();
        let file = safe_name(&name);
        let picture = f.picture;
        // a file that is there with its size is not downloaded again
        if let Some(size) = f.size {
            if std::fs::metadata(t.dir.join(&file)).is_ok_and(|m| m.len() == size) {
                let rel = format!("{}/{file}", t.rel_dir);
                done.resolved.by_key.insert(f.key.clone(), Some(if picture { format!("![[{rel}]]") } else { format!("[[{rel}]]") }));
                continue;
            }
            if size > t.max_bytes {
                done.resolved.by_key.insert(f.key.clone(), None);
                continue;
            }
        }
        let fetch = fetch.ok_or("this add-on has no connection to fetch files with")?;
        let bytes = match fetch.fetch(&f.request, t.max_bytes)? {
            Some(b) if b.len() as u64 <= t.max_bytes => b,
            Some(_) => return Err(format!("the file {name} is over the cap of {} bytes", t.max_bytes)),
            None => {
                done.resolved.by_key.insert(f.key.clone(), None);
                continue;
            }
        };
        if f.skip_repeat_below.is_some_and(|l| (bytes.len() as u64) < l) && !seen.insert(hash_of(&bytes)) {
            done.skipped += 1;
            done.resolved.by_key.insert(f.key.clone(), None);
            continue;
        }
        // the same bytes anywhere in the vault are linked, not saved again (ZAM-121, IMP-102)
        crate::vault::write_path(t.root, t.dir).map_err(|e| format!("{}: {e}", t.dir.display()))?;
        let stored = crate::media::dedup::store(t.root, &bytes, || {
            let (path, file) = free_path(t.dir, &file, &bytes);
            if !path.exists() {
                std::fs::create_dir_all(t.dir)?;
                match crate::fsutil::create_new(&path, &bytes) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e),
                }
            }
            Ok(PathBuf::from(format!("{}/{file}", t.rel_dir)))
        })
        .map_err(|e| format!("could not write a file in {}: {e}", t.dir.display()))?;
        let md = match stored {
            crate::media::dedup::Stored::New(rel) => {
                let rel = crate::vault::rel_to_string(&rel);
                if picture {
                    format!("![[{rel}]]")
                } else {
                    format!("[[{rel}]]")
                }
            }
            crate::media::dedup::Stored::Reused(rel) => style.link(&rel, f.display.as_deref().map_or(name.as_str(), str::trim), picture || crate::media::is_media(&rel), None),
        };
        done.resolved.by_key.insert(f.key.clone(), Some(md));
    }
    for tb in proposal.too_big.iter().filter(|t| sections.contains(&t.section)) {
        done.resolved.by_key.insert(tb.key.clone(), Some(not_downloaded(&super::safe::file_name(&tb.name), tb.size, &tb.url)));
    }
    // the index is written once the files are (IMP-100)
    let _ = crate::media::dedup::flush(t.root);
    Ok(done)
}
