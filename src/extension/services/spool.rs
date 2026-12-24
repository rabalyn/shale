//! The host's spool (EXT-101, EXT-017): the folder of the core's own place for an add-on (`<data>/shale/addon-host/<id>/spool/`,
//! EXT-480) where the body of an `http/request` with `to_blob` is put, so that no file travels in a message. A chat add-on reads
//! and writes files itself, so its spool is the **exchange folder** (EXT-481): the host puts into `in`, the helper into `out`.
//! A blob is a file below the spool
//! with its size and SHA-256 ([`BlobHandle`]); the host takes it (reads it, checks size and hash, removes it) when it has
//! written or refused the file, the spool is **bounded** (a request that would pass the limit is refused) and **cleaned**
//! (what a crash left is removed at the start and by [`Spool::clean`]).

use shale_source_protocol::validate::Validate;
use shale_source_protocol::BlobHandle;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// The most bytes the spool holds at once.
pub const MAX_SPOOL_BYTES: u64 = 512 * 1024 * 1024;

/// The folder of the exchange place that the host writes and the helper only reads (EXT-481).
pub const IN: &str = "in";
/// The folder of the exchange place that the helper writes (EXT-481).
pub const OUT: &str = "out";

pub struct Spool {
    dir: PathBuf,
    /// The exchange folder's `out`: where the files that the helper made are read from (EXT-481); none for a spool of the host alone.
    from: Option<PathBuf>,
    next: AtomicU64,
    limit: u64,
}

/// Renames the folder `dir` aside, and removes it, with what earlier runs renamed, on a thread: the caller waits for nothing but
/// the rename. False: the folder is there and was not renamed.
pub fn put_aside(dir: &Path) -> bool {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (Some(parent), Some(name)) = (dir.parent(), dir.file_name().and_then(|n| n.to_str())) else { return false };
    let marked = format!("{name}.old-");
    let gone = match std::fs::symlink_metadata(dir) {
        Ok(m) if !crate::fsutil::is_link(&m) && m.is_dir() => {
            let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
            let aside = parent.join(format!("{marked}{}-{nanos}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
            crate::fsutil::rename_noreplace(dir, &aside).is_ok()
        }
        Ok(_) => false,
        Err(e) => e.kind() == io::ErrorKind::NotFound,
    };
    let entries = std::fs::read_dir(parent).into_iter().flatten().flatten();
    let left: Vec<PathBuf> = entries.filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(&marked)) && e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
    remove_on_thread(left);
    gone
}

/// Removes folders without the caller waiting. What stays is removed at a later start.
pub fn remove_on_thread(folders: Vec<PathBuf>) {
    if folders.is_empty() {
        return;
    }
    let remove = move || {
        for folder in folders {
            if let Err(e) = std::fs::remove_dir_all(&folder) {
                if e.kind() != io::ErrorKind::NotFound {
                    tracing::warn!("an old folder could not be removed: {e}");
                }
            }
        }
    };
    if std::thread::Builder::new().name("extension-clean".into()).spawn(remove).is_err() {
        tracing::warn!("could not start the thread that removes old folders");
    }
}

fn io_err(why: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.into())
}

impl Spool {
    /// The spool below `dir` (made when missing); what an earlier run left in it is removed.
    pub fn new(dir: &Path) -> io::Result<Spool> {
        Spool::with_limit(dir, MAX_SPOOL_BYTES)
    }

    /// The spool below `dir` as it is, to take or remove a blob that the add-on of this folder answered with (EXT-101). Nothing is made and
    /// nothing is cleaned away, unlike [`Spool::new`]: the helper of the add-on may be running and writing into it.
    pub fn existing(dir: &Path) -> Spool {
        Spool { dir: dir.to_path_buf(), from: None, next: AtomicU64::new(0), limit: MAX_SPOOL_BYTES }
    }

    pub fn with_limit(dir: &Path, limit: u64) -> io::Result<Spool> {
        make_folder(dir)?;
        let spool = Spool { dir: dir.to_path_buf(), from: None, next: AtomicU64::new(0), limit };
        spool.clean(Duration::ZERO);
        Ok(spool)
    }

    /// The exchange spool of a chat add-on below `home` (EXT-481), with what an earlier run left in both folders removed.
    pub fn exchange(home: &Path) -> io::Result<Spool> {
        let (dir, from) = (home.join(IN), home.join(OUT));
        for folder in [home, &dir, &from] {
            make_folder(folder)?;
        }
        let spool = Spool { dir, from: Some(from), next: AtomicU64::new(0), limit: MAX_SPOOL_BYTES };
        spool.clean(Duration::ZERO);
        Ok(spool)
    }

    /// The spool's folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn files(&self) -> Vec<PathBuf> {
        let mut files = files_below(&self.dir);
        if let Some(from) = &self.from {
            files.extend(files_below(from));
        }
        files
    }

    /// The bytes the spool holds.
    pub fn size(&self) -> u64 {
        self.files().iter().filter_map(|p| p.metadata().ok()).map(|m| m.len()).sum()
    }

    /// Put `bytes` in the spool; refused when it would pass the limit.
    pub fn put(&self, bytes: &[u8]) -> io::Result<BlobHandle> {
        if self.size() + bytes.len() as u64 > self.limit {
            return Err(io::Error::other("the spool of this add-on is full"));
        }
        let sha256 = crate::digest::sha256_hex(bytes);
        let path = format!("{}/{sha256}-{}.blob", &sha256[..2], self.next.fetch_add(1, Ordering::SeqCst));
        let abs = self.dir.join(&path);
        if let Some(parent) = abs.parent() {
            make_folder(parent)?;
        }
        crate::fsutil::create_new(&abs, bytes)?;
        Ok(BlobHandle { path, size: bytes.len() as u64, sha256 })
    }

    /// The file of a blob. In an exchange spool a name without a folder is a file the helper made (it is read from `out`); a path with
    /// a folder is one the host put (in `in`, which the helper cannot write). No folder on the way may be a link (EXT-482).
    fn abs(&self, handle: &BlobHandle) -> io::Result<PathBuf> {
        handle.validate().map_err(|e| io_err(e.to_string()))?;
        let base = match &self.from {
            Some(from) if !handle.path.contains('/') => from,
            _ => &self.dir,
        };
        let abs = base.join(&handle.path);
        for folder in abs.ancestors().skip(1).take_while(|a| a.starts_with(base)) {
            if std::fs::symlink_metadata(folder).is_ok_and(|m| crate::fsutil::is_link(&m)) {
                return Err(io_err("a folder of the spool is a link"));
            }
        }
        Ok(abs)
    }

    /// The bytes of a blob, after the checks of its size (at most `max`) and its hash; the blob is dropped either way.
    pub fn take(&self, handle: &BlobHandle, max: u64) -> io::Result<Vec<u8>> {
        let abs = self.abs(handle)?;
        let result = (|| {
            if handle.size > max {
                return Err(io_err(format!("the blob is {} bytes, more than the cap of {max}", handle.size)));
            }
            let mut bytes = Vec::new();
            crate::fsutil::open_plain_file(&abs)?.take(max.saturating_add(1)).read_to_end(&mut bytes)?;
            if bytes.len() as u64 != handle.size || crate::digest::sha256_hex(&bytes) != handle.sha256 {
                return Err(io_err("the blob is not what its handle says"));
            }
            Ok(bytes)
        })();
        let _ = std::fs::remove_file(&abs);
        result
    }

    /// Up to `max` bytes of a blob from `offset` on, for `http/read` (EXT-110); the blob stays. Fails when the file is not what its
    /// handle says (its size) or `offset` is past the end.
    pub fn read_range(&self, handle: &BlobHandle, offset: u64, max: usize) -> io::Result<Vec<u8>> {
        use std::io::{Seek, SeekFrom};
        let mut file = crate::fsutil::open_plain_file(&self.abs(handle)?)?;
        if file.metadata()?.len() != handle.size || offset > handle.size {
            return Err(io_err("the blob is not what its handle says"));
        }
        file.seek(SeekFrom::Start(offset))?;
        let mut bytes = Vec::new();
        file.take(max as u64).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    /// Drops a blob without reading it (a finished, expired or abandoned answer of `http/read`).
    pub fn remove(&self, handle: &BlobHandle) {
        if let Ok(abs) = self.abs(handle) {
            let _ = std::fs::remove_file(abs);
        }
    }

    /// Remove every file of the spool older than `age`; returns how many.
    pub fn clean(&self, age: Duration) -> usize {
        let now = SystemTime::now();
        let mut n = 0;
        for p in self.files() {
            let old = p.metadata().and_then(|m| m.modified()).ok().and_then(|t| now.duration_since(t).ok()).is_none_or(|d| d >= age);
            if old && std::fs::remove_file(&p).is_ok() {
                n += 1;
            }
        }
        n
    }
}

/// Makes the folder `dir` when it is missing. A link or a file at its place is refused: nothing is written or removed through it (EXT-482).
pub fn make_folder(dir: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(dir) {
        Ok(m) if crate::fsutil::is_link(&m) || !m.is_dir() => Err(io_err(format!("{} is a link or a file, not a folder of Shale", dir.display()))),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => std::fs::create_dir_all(dir),
        Err(e) => Err(e),
    }
}

fn files_below(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            out.extend(files_below(&e.path()));
        } else if kind.is_file() {
            out.push(e.path());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spool(tag: &str, limit: u64) -> (Spool, test_dir::TestDir) {
        let d = test_dir::TestDir::new(&format!("ext-spool-{tag}"));
        (Spool::with_limit(&d.join("spool"), limit).unwrap(), d)
    }

    // spec: EXT-101
    #[test]
    fn ext_101_a_blob_is_a_file_in_the_spool_with_its_size_and_hash_and_is_dropped_when_taken() {
        let (s, _d) = spool("take", 1 << 20);
        let h = s.put(b"hello").unwrap();
        assert_eq!((h.size, h.sha256.len()), (5, 64));
        h.validate().unwrap();
        assert_eq!(s.size(), 5);
        assert_eq!(s.take(&h, 100).unwrap(), b"hello");
        assert_eq!(s.size(), 0, "the blob is dropped once it was taken");
        assert!(s.take(&h, 100).is_err(), "and it can be taken once");
    }

    // spec: EXT-101
    #[test]
    fn ext_101_a_blob_over_the_cap_or_not_what_its_handle_says_is_refused_and_dropped() {
        let (s, _d) = spool("refuse", 1 << 20);
        let h = s.put(&[7u8; 50]).unwrap();
        assert!(s.take(&h, 10).is_err() && s.size() == 0, "over the cap");
        let h = s.put(b"abc").unwrap();
        let lie = BlobHandle { sha256: "0".repeat(64), ..h.clone() };
        assert!(s.take(&lie, 100).is_err(), "a handle with another hash");
        let h = s.put(b"abc").unwrap();
        for path in ["../x", "/abs", "a//b", "a\\b"] {
            assert!(s.take(&BlobHandle { path: path.into(), ..h.clone() }, 100).is_err(), "{path}");
        }
        assert_eq!(s.take(&h, 100).unwrap(), b"abc", "the blob itself is still there after the refused handles");
    }

    // spec: EXT-101
    #[test]
    fn ext_101_a_full_disk_at_any_write_step_leaves_no_partial_blob() {
        use shale_fsio::fault::{self, Fault, Step};
        // (a fault that never fires, to learn the steps)
        let (s, _d) = spool("full-steps", 1 << 20);
        let armed = fault::arm(Step::MoveRemove, usize::MAX, Fault::Error);
        s.put(b"hello").unwrap();
        let steps = fault::seen();
        drop(armed);
        assert!(steps.contains(&Step::Write) && steps.contains(&Step::Rename), "{steps:?}");
        for (i, step) in steps.iter().enumerate() {
            let (s, _d) = spool("full", 1 << 20);
            let armed = fault::arm(*step, steps[..i].iter().filter(|s| *s == step).count(), Fault::NoSpace);
            let result = s.put(b"hello");
            drop(armed);
            match result {
                Ok(h) => assert_eq!(s.take(&h, 100).unwrap(), b"hello", "{step:?}"),
                Err(_) => assert!(files_below(s.dir()).is_empty(), "{step:?}: a part of a blob is left"),
            }
        }
    }

    // spec: EXT-110
    #[test]
    fn ext_110_a_range_of_a_blob_is_read_and_the_blob_stays_until_it_is_removed() {
        let (s, _d) = spool("range", 1 << 20);
        let h = s.put(b"0123456789").unwrap();
        assert_eq!(s.read_range(&h, 0, 4).unwrap(), b"0123");
        assert_eq!(s.read_range(&h, 8, 4).unwrap(), b"89", "the rest, shorter than the chunk");
        assert_eq!(s.read_range(&h, 10, 4).unwrap(), b"", "at the end nothing is left");
        assert!(s.read_range(&h, 11, 4).is_err(), "past the end");
        assert!(s.read_range(&BlobHandle { path: "../x".into(), ..h.clone() }, 0, 4).is_err(), "a path out of the spool");
        assert!(s.read_range(&BlobHandle { size: 9, ..h.clone() }, 0, 4).is_err(), "a size that is not the file's");
        assert_eq!(s.size(), 10);
        s.remove(&h);
        assert_eq!(s.size(), 0);
        assert!(s.read_range(&h, 0, 4).is_err(), "removed");
        s.remove(&h);
    }

    // spec: EXT-101, EXT-017
    #[test]
    fn ext_017_the_spool_is_bounded_and_what_a_crash_left_is_cleaned() {
        let (s, d) = spool("bound", 10);
        s.put(&[1u8; 6]).unwrap();
        assert!(s.put(&[2u8; 6]).is_err(), "over the limit");
        s.put(&[3u8; 4]).unwrap();
        assert_eq!(s.clean(Duration::from_secs(3600)), 0, "young files stay");
        assert_eq!(s.clean(Duration::ZERO), 2);
        assert_eq!(s.size(), 0);
        s.put(&[1u8; 6]).unwrap();
        // a new spool over the same folder starts empty
        let again = Spool::with_limit(&d.join("spool"), 10).unwrap();
        assert_eq!(again.size(), 0);
    }

    // spec: EXT-482
    #[cfg(unix)]
    #[test]
    fn ext_482_a_spool_folder_that_is_a_link_is_refused_and_nothing_behind_it_is_touched() {
        let d = test_dir::TestDir::new("ext-spool-link");
        let other = d.join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("keep"), b"keep").unwrap();
        std::os::unix::fs::symlink(&other, d.join("spool")).unwrap();
        assert!(Spool::new(&d.join("spool")).is_err(), "the folder of a spool is no link");
        assert!(Spool::exchange(&d.join("spool")).is_err(), "nor is the home of an exchange");
        std::fs::create_dir_all(d.join("home")).unwrap();
        std::os::unix::fs::symlink(&other, d.join("home").join(OUT)).unwrap();
        assert!(Spool::exchange(&d.join("home")).is_err(), "nor is `out`");
        let h = BlobHandle { path: "keep".into(), size: 4, sha256: crate::digest::sha256_hex(b"keep") };
        let linked = Spool::existing(&d.join("spool"));
        assert!(linked.take(&h, 100).is_err() && linked.read_range(&h, 0, 4).is_err());
        linked.remove(&h);
        assert_eq!(std::fs::read(other.join("keep")).unwrap(), b"keep");
    }

    // spec: EXT-481, EXT-482
    #[test]
    fn ext_481_an_exchange_spool_puts_into_in_and_takes_the_helpers_files_from_out() {
        let d = test_dir::TestDir::new("ext-spool-exchange");
        std::fs::create_dir_all(d.join(OUT)).unwrap();
        std::fs::write(d.join(OUT).join("old"), b"left by a run that died").unwrap();
        let s = Spool::exchange(&d).unwrap();
        assert!(!d.join(OUT).join("old").exists(), "both folders start empty");
        let put = s.put(b"to the helper").unwrap();
        assert!(d.join(IN).join(&put.path).is_file());
        std::fs::write(d.join(OUT).join("m1"), b"from the helper").unwrap();
        let made = BlobHandle { path: "m1".into(), size: 15, sha256: crate::digest::sha256_hex(b"from the helper") };
        assert_eq!(s.size(), 13 + 15);
        assert_eq!(s.take(&made, 100).unwrap(), b"from the helper");
        assert_eq!(s.take(&put, 100).unwrap(), b"to the helper");
        assert_eq!(s.size(), 0);
    }

    // spec: EXT-482
    #[cfg(unix)]
    #[test]
    fn ext_482_a_link_the_helper_put_in_the_place_of_a_blob_is_not_followed() {
        let d = test_dir::TestDir::new("ext-spool-blob-link");
        std::fs::write(d.join("secret"), b"secret").unwrap();
        let s = Spool::exchange(&d.join("home")).unwrap();
        std::os::unix::fs::symlink(d.join("secret"), d.join("home").join(OUT).join("m1")).unwrap();
        let h = BlobHandle { path: "m1".into(), size: 6, sha256: crate::digest::sha256_hex(b"secret") };
        assert!(s.read_range(&h, 0, 6).is_err());
        assert!(s.take(&h, 100).is_err());
        assert_eq!(std::fs::read(d.join("secret")).unwrap(), b"secret", "only the link is removed");
        assert!(std::fs::symlink_metadata(d.join("home").join(OUT).join("m1")).is_err());
    }
}
