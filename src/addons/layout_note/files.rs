//! The lazy files of a layout proposal (EXT-101, ADR-0063, ZAM-053, ZAM-054, ZAM-121): a file in a proposal is a request
//! that the host runs only when its section is new or changed. The answer is a blob in the host's spool (never a file in a
//! message); the host writes it below `<account folder>/data/<YYYY>/<MM>/<note name> files/` under the entry's name,
//! link-safe and never overwritten, links a file the vault holds already instead of storing it again (media dedup,
//! IMP-102, IMP-103, ZAM-121), and leaves out a small file that repeats an earlier one of the item when the entry says so
//! (`skip_repeat_below`, the signature logo of ZAM-054).

use super::section::{not_downloaded, Resolved};
use crate::busy::Cancel;
use crate::media::dedup::{self, Reuse, Wanted};
use shale_source_protocol::{HttpRequest, LayoutProposal};
use std::collections::{HashMap, HashSet};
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

/// Whether the file at `p` holds exactly `bytes`: the size first; a file that cannot be read does not.
fn holds(p: &Path, bytes: &[u8]) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.len() == bytes.len() as u64) && crate::fsutil::read(p).is_ok_and(|b| b == bytes)
}

/// The path for a file: the name itself, or the file of the same bytes that is there, or a numbered name when another
/// file holds it (never overwritten, DATA-013).
fn free_path(dir: &Path, file: &str, bytes: &[u8]) -> (PathBuf, String) {
    let same = |p: &Path| holds(p, bytes);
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

/// What the downloads of a proposal gave, by the key of the file (EXT-101): a file the source does not give is `None`. Nothing of it is in the vault: the
/// bytes wait in a private folder of Shale outside the vault (a folder of its own below `base`, next to the spool) until the note is written under the
/// vault lock (EXT-097, #1377), and `place` reads one file at a time. The folder is removed when this is dropped, on every path.
pub struct Fetched {
    dir: crate::fsutil::OwnDir,
    files: HashMap<String, Option<PathBuf>>,
}

impl Fetched {
    /// A folder of its own below `base` (made when missing).
    pub fn new(base: &Path) -> Result<Fetched, String> {
        let dir = crate::fsutil::OwnDir::new_in(base).map_err(|e| format!("the folder for the downloads could not be made in {} ({e})", base.display()))?;
        Ok(Fetched { dir, files: HashMap::new() })
    }

    fn has(&self, key: &str) -> bool {
        self.files.contains_key(key)
    }

    fn keep(&mut self, key: &str, bytes: Option<&[u8]>) -> Result<(), String> {
        let path = match bytes {
            Some(b) => {
                let path = self.dir.path().join(format!("{}", self.files.len()));
                crate::fsutil::create_new(&path, b).map_err(|e| format!("a download could not be kept in {} ({e})", self.dir.path().display()))?;
                Some(path)
            }
            None => None,
        };
        self.files.insert(key.to_string(), path);
        Ok(())
    }
}

/// What [`place`] came to.
pub enum Placed {
    Done(Done),
    /// A file that the note needs now was not fetched (the note changed while the files came): fetch it and place again.
    Missing,
}

/// A file that needs no download: the one that is there with the size the source reports (its link), or one over the cap (left out: `None`).
fn settled(t: &Target, file: &str, size: Option<u64>, picture: bool) -> Option<Option<String>> {
    let size = size?;
    if std::fs::metadata(t.dir.join(file)).is_ok_and(|m| m.len() == size) {
        let rel = format!("{}/{file}", t.rel_dir);
        return Some(Some(if picture { format!("![[{rel}]]") } else { format!("[[{rel}]]") }));
    }
    (size > t.max_bytes).then_some(None)
}

/// Download the files of the sections `sections` (the ids that are new or changed, EXT-097 c) that are not in `got` yet and need a download.
/// Nothing is written into the vault, and the vault lock is not held (SYNC-013: never during a download).
pub fn fetch(fetch: Option<&dyn Fetch>, t: &Target, proposal: &LayoutProposal, sections: &[String], got: &mut Fetched) -> Result<(), String> {
    for f in proposal.files.iter().filter(|f| sections.contains(&f.section)) {
        let name = f.name.trim().to_string();
        if got.has(&f.key) || settled(t, &safe_name(&name), f.size, f.picture).is_some() {
            continue;
        }
        let fetch = fetch.ok_or("this add-on has no connection to fetch files with")?;
        let bytes = match fetch.fetch(&f.request, t.max_bytes)? {
            Some(b) if b.len() as u64 <= t.max_bytes => Some(b),
            Some(_) => return Err(format!("the file {name} is over the cap of {} bytes", t.max_bytes)),
            None => None,
        };
        got.keep(&f.key, bytes.as_deref())?;
    }
    Ok(())
}

/// Look in the vault for the files that [`fetch`] gave (IMP-101, #1531): the downloaded files are hashed and the candidates of the index with the same
/// bytes are **read** here, with no vault lock held (the caller takes it after this), and what was proved comes back as the [`Reuse`] that [`place`]
/// takes: under the lock it links a file only after one `stat` shows the stamp it had when it was read, and writes its own file otherwise.
pub fn prove(t: &Target, proposal: &LayoutProposal, sections: &[String], got: &Fetched) -> Reuse {
    let wanted: Vec<Wanted> = proposal.files.iter().filter(|f| sections.contains(&f.section)).filter_map(|f| got.files.get(&f.key).cloned().flatten()).map(Wanted::File).collect();
    if wanted.is_empty() || dedup::Sizes::of(t.root).is_empty() {
        return Reuse::Never;
    }
    dedup::check_held(t.root, wanted, &Cancel::default(), &|_| {}).map_or(Reuse::Never, Reuse::Held)
}

/// Write the downloaded `bytes` as the file `file` of the item's folder and give its vault-relative path (DATA-013): a taken name gets a number, and a
/// name that another file takes while this one is written is never taken for ours unless that file holds the same bytes.
fn put_file(t: &Target, file: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    put_picked(t, bytes, || free_path(t.dir, file, bytes))
}

/// [`put_file`] with the choice of the name as a parameter, so that a test can take the name between the choice and the write.
pub(super) fn put_picked(t: &Target, bytes: &[u8], mut pick: impl FnMut() -> (PathBuf, String)) -> std::io::Result<PathBuf> {
    for _ in 0..100 {
        let (path, name) = pick();
        let rel = PathBuf::from(format!("{}/{name}", t.rel_dir));
        // a file that is there is taken only after its bytes were compared now: the choice of the name is no proof of it
        if holds(&path, bytes) {
            return Ok(rel);
        }
        std::fs::create_dir_all(t.dir)?;
        match crate::fsutil::create_new(&path, bytes) {
            Ok(()) => return Ok(rel),
            // someone made the name since it was free: look again, which takes it when it is the same file and the next number when it is not
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("no free name for the file"))
}

/// Write what [`fetch`] gave for the sections `sections` into the item's files folder and link it (the caller holds the vault lock). The files
/// of any other section are not looked at again. `reuse` is what [`prove`] made before the lock was taken: nothing is read here to look for a file
/// of the vault (IMP-101).
pub fn place(t: &Target, proposal: &LayoutProposal, sections: &[String], got: &Fetched, reuse: &Reuse) -> Result<Placed, String> {
    let mut done = Done::default();
    let below = proposal.files.iter().filter(|f| sections.contains(&f.section)).filter_map(|f| f.skip_repeat_below).max().unwrap_or(0);
    let mut seen = if below > 0 { seen_in(t.dir, below) } else { HashSet::new() };
    let style = crate::media::dedup::LinkStyle::of(t.root);
    for f in proposal.files.iter().filter(|f| sections.contains(&f.section)) {
        let name = f.name.trim().to_string();
        let file = safe_name(&name);
        let picture = f.picture;
        // a file that is there with its size is not downloaded again
        if let Some(md) = settled(t, &file, f.size, picture) {
            done.resolved.by_key.insert(f.key.clone(), md);
            continue;
        }
        let kept: Vec<u8> = match got.files.get(&f.key) {
            Some(Some(path)) => crate::fsutil::read(path).map_err(|e| format!("a download could not be read again ({e})"))?,
            Some(None) => {
                done.resolved.by_key.insert(f.key.clone(), None);
                continue;
            }
            None => return Ok(Placed::Missing),
        };
        let bytes: &[u8] = &kept;
        if f.skip_repeat_below.is_some_and(|l| (bytes.len() as u64) < l) && !seen.insert(hash_of(bytes)) {
            done.skipped += 1;
            done.resolved.by_key.insert(f.key.clone(), None);
            continue;
        }
        // the same bytes anywhere in the vault are linked, not saved again (ZAM-121, IMP-102)
        crate::vault::write_path(t.root, t.dir).map_err(|e| format!("{}: {e}", t.dir.display()))?;
        let stored = crate::media::dedup::store(t.root, bytes, reuse, || put_file(t, &file, bytes)).map_err(|e| format!("could not write a file in {}: {e}", t.dir.display()))?;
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
    Ok(Placed::Done(done))
}
