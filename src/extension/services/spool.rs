//! The host's spool (EXT-101, EXT-017): the folder in an add-on's data area (`<data>/shale/addons/<id>/spool/`) where the
//! body of an `http/request` with `to_blob` is put, so that no file travels in a message. A blob is a file below the spool
//! with its size and SHA-256 ([`BlobHandle`]); the host takes it (reads it, checks size and hash, removes it) when it has
//! written or refused the file, the spool is **bounded** (a request that would pass the limit is refused) and **cleaned**
//! (what a crash left is removed at the start and by [`Spool::clean`]).

use shale_source_protocol::validate::Validate;
use shale_source_protocol::BlobHandle;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// The most bytes the spool holds at once.
pub const MAX_SPOOL_BYTES: u64 = 512 * 1024 * 1024;

pub struct Spool {
    dir: PathBuf,
    next: AtomicU64,
    limit: u64,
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
        Spool { dir: dir.to_path_buf(), next: AtomicU64::new(0), limit: MAX_SPOOL_BYTES }
    }

    pub fn with_limit(dir: &Path, limit: u64) -> io::Result<Spool> {
        std::fs::create_dir_all(dir)?;
        let spool = Spool { dir: dir.to_path_buf(), next: AtomicU64::new(0), limit };
        spool.clean(Duration::ZERO);
        Ok(spool)
    }

    /// The spool's folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The bytes the spool holds.
    pub fn size(&self) -> u64 {
        files_below(&self.dir).iter().filter_map(|p| p.metadata().ok()).map(|m| m.len()).sum()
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
            std::fs::create_dir_all(parent)?;
        }
        crate::fsutil::create_new(&abs, bytes)?;
        Ok(BlobHandle { path, size: bytes.len() as u64, sha256 })
    }

    fn abs(&self, handle: &BlobHandle) -> io::Result<PathBuf> {
        handle.validate().map_err(|e| io_err(e.to_string()))?;
        Ok(self.dir.join(&handle.path))
    }

    /// The bytes of a blob, after the checks of its size (at most `max`) and its hash; the blob is dropped either way.
    pub fn take(&self, handle: &BlobHandle, max: u64) -> io::Result<Vec<u8>> {
        let abs = self.abs(handle)?;
        let result = (|| {
            if handle.size > max {
                return Err(io_err(format!("the blob is {} bytes, more than the cap of {max}", handle.size)));
            }
            let bytes = crate::fsutil::read(&abs)?;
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
        use std::io::{Read, Seek, SeekFrom};
        let abs = self.abs(handle)?;
        let mut file = crate::fsutil::open_read(abs)?;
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
        for p in files_below(&self.dir) {
            let old = p.metadata().and_then(|m| m.modified()).ok().and_then(|t| now.duration_since(t).ok()).is_none_or(|d| d >= age);
            if old && std::fs::remove_file(&p).is_ok() {
                n += 1;
            }
        }
        n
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
}
