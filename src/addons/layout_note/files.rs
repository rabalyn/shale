//! The lazy files of a layout proposal (EXT-101, ADR-0063, ZAM-053, ZAM-054, ZAM-121): a file in a proposal is a request
//! that the host runs only when its section is new or changed. The answer is a blob in the host's spool (never a file in a
//! message); the host writes it below `<account folder>/data/<YYYY>/<MM>/<note name> files/` under the entry's name,
//! link-safe and never overwritten, links a file the vault holds already instead of storing it again (media dedup,
//! IMP-102, IMP-103, ZAM-121), and leaves out a small file that repeats an earlier one of the item when the entry says so
//! (`skip_repeat_below`, the signature logo of ZAM-054).
//!
//! A file in the item's folder is taken for an attachment without a download only when Shale recorded that it wrote it for this attachment and it was
//! read now and still holds those bytes (EXT-415); its name and size say nothing.

use super::section::{not_downloaded, Resolved};
use crate::busy::Cancel;
use crate::git::TreeGuard;
use crate::media::dedup::{self, Reuse, Stamp, Wanted, Wrote};
use shale_source_protocol::{FileRequest, HttpRequest, LayoutProposal};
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
    /// What names the item among all of the vault (account folder, family, identity): the record of its files is kept by it (EXT-415).
    pub item: &'a str,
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

/// The hashes of the small files the item's folder holds already (the logos an earlier section brought). What an interrupted write left under a hidden name is no
/// file of the item: the picture itself is not there yet (DATA-021).
fn seen_in(dir: &Path, below: u64) -> HashSet<String> {
    let mut seen = HashSet::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return seen };
    for e in entries.flatten().filter(|e| !shale_fsio::is_save_leftover(&e.file_name().to_string_lossy())) {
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

/// The names a file may have: its own, then numbered ones.
fn names(file: &str) -> impl Iterator<Item = String> + '_ {
    let (stem, ext) = match file.rfind('.') {
        Some(i) if i > 0 => (&file[..i], &file[i..]),
        _ => (file, ""),
    };
    std::iter::once(file.to_string()).chain((2..).map(move |n| format!("{stem}-{n}{ext}")))
}

/// The file of the folder `dir` under the name `file` or a numbered one after it that holds exactly `bytes`.
fn own_file(dir: &Path, file: &str, bytes: &[u8]) -> Option<String> {
    names(file).take_while(|n| dir.join(n).exists()).find(|n| holds(&dir.join(n), bytes))
}

/// The path for a file: the name itself, or the file of the same bytes that is there, or a numbered name when another
/// file holds it (never overwritten, DATA-013).
fn free_path(dir: &Path, file: &str, bytes: &[u8]) -> (PathBuf, String) {
    let free = names(file).map(|n| (dir.join(&n), n)).find(|(p, _)| !p.exists() || holds(p, bytes));
    free.expect("the numbers do not run out")
}

/// What the downloads of a proposal gave, by the key of the file (EXT-101): a file the source does not give is `None`. Nothing of it is in the vault: the
/// bytes wait in a private folder of Shale outside the vault (a folder of its own below `base`, next to the spool) until the note is written under the
/// vault lock (EXT-097, #1377), and `place` reads one file at a time. The folder is removed when this is dropped, on every path.
pub struct Fetched {
    dir: crate::fsutil::OwnDir,
    files: HashMap<String, Option<PathBuf>>,
    /// The files of the item's folder that were proven to be an attachment's (EXT-415): by key, the name and what the file looked like when it was read.
    known: HashMap<String, (String, Stamp)>,
}

impl Fetched {
    /// A folder of its own below `base` (made when missing).
    pub fn new(base: &Path) -> Result<Fetched, String> {
        let dir = crate::fsutil::OwnDir::new_in(base).map_err(|e| format!("the folder for the downloads could not be made in {} ({e})", base.display()))?;
        Ok(Fetched { dir, files: HashMap::new(), known: HashMap::new() })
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

/// What the record of an attachment's file is kept by: the hash of the item, the file's key and what is asked of the source (only the hash: an address can
/// hold a signed part or a token, and the cache file is plain).
fn attachment(t: &Target, f: &FileRequest) -> String {
    hash_of(serde_json::json!([t.item, f.key, f.request.method, f.request.url]).to_string().as_bytes())
}

/// The name in the item's folder of the file Shale wrote for `f`, **read now** and holding those bytes (EXT-415), and its stamp. None on any doubt: no record,
/// another size at the source, another folder, a file that is gone, changed or unreadable. Never under the vault's lock.
fn known_file(t: &Target, f: &FileRequest) -> Option<(String, Stamp)> {
    let size = f.size?;
    let wrote = dedup::written(t.root, &attachment(t, f)).filter(|w| w.size == size)?;
    let rel = crate::vault::rel_to_string(&wrote.rel);
    let name = rel.strip_prefix(t.rel_dir)?.strip_prefix('/').filter(|n| !n.contains('/'))?;
    let stamp = dedup::prove_file(&t.dir.join(name), &wrote.hash, wrote.size)?;
    Some((name.to_string(), stamp))
}

/// Record that the file `name` of the item's folder, which holds `bytes`, is the file of `f`.
fn remember(t: &Target, f: &FileRequest, name: &str, bytes: &[u8]) {
    let rel = PathBuf::from(format!("{}/{name}", t.rel_dir));
    dedup::set_written(t.root, attachment(t, f), Wrote { rel, size: bytes.len() as u64, hash: hash_of(bytes) });
}

/// The link of the file `name` of the item's folder.
fn own_link(t: &Target, name: &str, picture: bool) -> String {
    let rel = format!("{}/{name}", t.rel_dir);
    if picture {
        format!("![[{rel}]]")
    } else {
        format!("[[{rel}]]")
    }
}

/// A file that needs no download: the proven one that one `stat` still shows as it was read (its name), or one over the cap (left out: `None`).
fn settled(t: &Target, got: &Fetched, f: &FileRequest) -> Option<Option<String>> {
    if let Some((name, stamp)) = got.known.get(&f.key) {
        if dedup::still(&t.dir.join(name), stamp) {
            return Some(Some(name.clone()));
        }
    }
    f.size.is_some_and(|s| s > t.max_bytes).then_some(None)
}

/// Download the files of the sections `sections` (the ids that are new or changed, EXT-097 c) that are not in `got` yet and need a download.
/// Nothing is written into the vault, and the vault lock is not held (SYNC-013: never during a download); the files of the folder that may be an
/// attachment's are read here (EXT-415).
pub fn fetch(fetch: Option<&dyn Fetch>, t: &Target, proposal: &LayoutProposal, sections: &[String], got: &mut Fetched) -> Result<(), String> {
    for f in proposal.files.iter().filter(|f| sections.contains(&f.section)) {
        let name = f.name.trim().to_string();
        if got.has(&f.key) {
            continue;
        }
        match known_file(t, f) {
            Some(known) => got.known.insert(f.key.clone(), known),
            None => got.known.remove(&f.key),
        };
        if settled(t, got, f).is_some() {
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
        crate::fsutil::make_dirs_in(t.root, t.dir)?;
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
pub fn place(tree: &TreeGuard, t: &Target, proposal: &LayoutProposal, sections: &[String], got: &Fetched, reuse: &Reuse) -> Result<Placed, String> {
    tree.covers(t.root).map_err(|e| e.to_string())?;
    let mut done = Done::default();
    let below = proposal.files.iter().filter(|f| sections.contains(&f.section)).filter_map(|f| f.skip_repeat_below).max().unwrap_or(0);
    let mut seen = if below > 0 { seen_in(t.dir, below) } else { HashSet::new() };
    let style = crate::media::dedup::LinkStyle::of(t.root);
    // the names of the item's folder that this write linked, so that a repeated logo is told from the one file that is itself on disk
    let mut linked = HashSet::new();
    for f in proposal.files.iter().filter(|f| sections.contains(&f.section)) {
        let name = f.name.trim().to_string();
        let file = safe_name(&name);
        let picture = f.picture;
        // the file that is known to be this attachment's is not downloaded again (EXT-415)
        if let Some(known) = settled(t, got, f) {
            linked.extend(known.clone());
            done.resolved.by_key.insert(f.key.clone(), known.map(|n| own_link(t, &n, picture)));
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
        let logo = f.skip_repeat_below.is_some_and(|l| (bytes.len() as u64) < l);
        // the item's folder holds these bytes under the entry's name (a file without a record, EXT-415): it stays, with its link, and is recorded
        if let Some(own) = own_file(t.dir, &file, bytes).filter(|n| !(logo && linked.contains(n))) {
            remember(t, f, &own, bytes);
            done.resolved.by_key.insert(f.key.clone(), Some(own_link(t, &own, picture)));
            seen.insert(hash_of(bytes));
            linked.insert(own);
            continue;
        }
        if logo && !seen.insert(hash_of(bytes)) {
            done.skipped += 1;
            done.resolved.by_key.insert(f.key.clone(), None);
            continue;
        }
        // the same bytes anywhere in the vault are linked, not saved again (ZAM-121, IMP-102)
        crate::vault::write_path(t.root, t.dir).map_err(|e| format!("{}: {e}", t.dir.display()))?;
        let stored = crate::media::dedup::store(t.root, bytes, reuse, || put_file(t, &file, bytes)).map_err(|e| format!("could not write a file in {}: {e}", t.dir.display()))?;
        let md = match stored {
            crate::media::dedup::Stored::New(rel) => {
                // (`put_file` writes into the item's folder only)
                let own = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                remember(t, f, &own, bytes);
                linked.insert(own.clone());
                own_link(t, &own, picture)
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
