//! What an import must have read before it links an existing file (IMP-101, #1531): a file of the vault is linked
//! only after its bytes were read, hashed in pieces and gave the wanted hash. A file whose size and modification
//! time look as the index says is no proof: another program (a restore, a sync client) can leave other bytes with
//! the same size and time.
//!
//! The read is bounded and honest ([`read_proved`]): a link or a thing that is no plain file is not read (SEC-047);
//! a file of another size than the wanted one is not read at all; the read stops one byte after the wanted length;
//! the file's stamp ([`Stamp`]: size, modification time, which file it is and when it was last changed) is taken
//! before, from the opened handle and after, and any difference, a stamp that cannot be read completely, an error or
//! an unreadable file means "not proved": the import then writes its own file.
//!
//! The read costs time (one read of the file's size per reused file; on a slow mount as long as that takes), so it
//! never runs on the window's thread: [`check_held`] runs on a worker and makes a [`Held`], which says which file it
//! proved for which bytes and what the file's stamp was; a caller on the window's thread links such a file only when
//! one `stat` (on Windows: one look at the file's attributes) still shows that stamp ([`Reuse::Held`]). What no worker proved is written as the import's own file
//! ([`Reuse::Never`]).

use super::{eligible, hash_file, index, sha256_hex, MIN_SIZE};
use crate::busy::Cancel;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The size of the pieces a file is read in (as [`hash_file`]).
const PIECE: usize = 64 * 1024;

/// How an import looks for an existing file with the bytes it would write.
#[derive(Clone, Debug, Default)]
pub enum Reuse {
    /// never: the import writes its own file. The safe choice, and the default of every caller on the window's thread
    /// that has no [`Held`].
    #[default]
    Never,
    /// read the candidates of the index here (IMP-101): only for a caller that is not the window's thread and that
    /// may take the time (a worker, the command line)
    Read,
    /// link what a worker proved before ([`check_held`]), after a `stat` that shows the same stamp
    Held(Held),
}

/// What a file looked like: size, modification time, which file it is and when it was last changed (Unix: device,
/// inode and `ctime`; Windows: volume, file ID and change time). Another stamp than the one taken before the read
/// means the file was not the same while it was read. A stamp is whole or there is none: without one the file is
/// never taken as proved. Taken by path ([`Stamp::at`]) or from a handle ([`Stamp::of_file`]), the same way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    len: u64,
    mtime: SystemTime,
    #[cfg(unix)]
    id: (u64, u64, i64, i64),
    #[cfg(windows)]
    id: crate::fsutil::ChangeStamp,
}

impl Stamp {
    /// The stamp of the plain file at `path`, without following a link; none for anything else. Reads nothing.
    pub(crate) fn at(path: &Path) -> Option<Stamp> {
        #[cfg(test)]
        if hooks::no_stamp() {
            return None;
        }
        #[cfg(windows)]
        {
            Stamp::of_file(&crate::fsutil::open_attributes(path).ok()?)
        }
        #[cfg(not(windows))]
        {
            fs::symlink_metadata(path).ok().filter(fs::Metadata::is_file).and_then(|m| Stamp::of(&m))
        }
    }

    /// The stamp of an open file; none when it is no plain file.
    fn of_file(file: &fs::File) -> Option<Stamp> {
        let meta = file.metadata().ok().filter(fs::Metadata::is_file)?;
        #[cfg(windows)]
        {
            Some(Stamp { len: meta.len(), mtime: meta.modified().ok()?, id: crate::fsutil::change_stamp(file)? })
        }
        #[cfg(not(windows))]
        {
            Stamp::of(&meta)
        }
    }

    /// None when the system gives no modification time.
    #[cfg(not(windows))]
    fn of(meta: &fs::Metadata) -> Option<Stamp> {
        let mtime = meta.modified().ok()?;
        Some(Stamp {
            len: meta.len(),
            mtime,
            #[cfg(unix)]
            id: unix_id(meta),
        })
    }

    /// The modification time as the index keeps it, nanoseconds since 1970.
    pub(crate) fn mtime_ns(&self) -> u64 {
        self.mtime.duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0)
    }
}

#[cfg(unix)]
fn unix_id(meta: &fs::Metadata) -> (u64, u64, i64, i64) {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
}

/// What [`read_proved`] found.
pub(super) enum Read {
    /// the file holds the wanted bytes, and was the same file before, during and after the read
    Proved(Stamp),
    /// the file was read whole and holds other bytes (with this hash), and was the same before, during and after
    Other(String, Stamp),
    /// the file is gone, or is no plain file (a link, a folder)
    Gone,
    /// the file is there but nothing is proved of it: another size, it changed while it was read, it grew, it could
    /// not be read, or its stamp cannot be read
    Unproved,
}

/// Read the file at `path` and say whether it holds the bytes with `hash` and `len` bytes (see the module's words).
/// `stop` is asked between two pieces: true ends the read as not proved.
pub(super) fn read_proved(path: &Path, hash: &str, len: u64, stop: &dyn Fn() -> bool) -> Read {
    // a link is no file of the vault (SEC-047): it is never read through
    let Ok(meta) = fs::symlink_metadata(path) else { return Read::Gone };
    if !meta.is_file() {
        return Read::Gone;
    }
    // another size than the wanted one: nothing is read
    if meta.len() != len {
        return Read::Unproved;
    }
    let Some(before) = Stamp::at(path) else { return Read::Unproved };
    let Ok(mut file) = crate::fsutil::open_read(path) else { return Read::Unproved };
    let Some(opened) = Stamp::of_file(&file) else { return Read::Unproved };
    if opened != before {
        return Read::Unproved;
    }
    let Ok((got, read)) = hash_pieces(&mut file, len, stop) else { return Read::Unproved };
    #[cfg(test)]
    hooks::run_during(path);
    let handle = Stamp::of_file(&file);
    let after = Stamp::at(path);
    // the same file before, in the open handle and after, and no byte more than the wanted length
    if handle.as_ref() != Some(&before) || after.as_ref() != Some(&before) || read != len {
        return Read::Unproved;
    }
    if got == hash {
        Read::Proved(before)
    } else {
        Read::Other(got, before)
    }
}

/// The SHA-256 of what the open file gives, in pieces of [`PIECE`], and how many bytes that was. At most `len + 1`
/// bytes are read: a file that grew gives one more than `len`, which the caller sees.
fn hash_pieces(file: &mut fs::File, len: u64, stop: &dyn Fn() -> bool) -> io::Result<(String, u64)> {
    let mut context = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
    let mut buf = vec![0u8; PIECE];
    let mut total = 0u64;
    let mut bounded = (&*file).take(len.saturating_add(1));
    loop {
        if stop() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "stopped"));
        }
        let n = bounded.read(&mut buf)?;
        if n == 0 {
            break;
        }
        context.update(&buf[..n]);
        total += n as u64;
        #[cfg(test)]
        hooks::counted(n as u64);
    }
    Ok((context.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect(), total))
}

/// The stamp of the file at `path` when it was read now and holds the bytes with `hash` and `len` bytes (IMP-101); never on the window's thread.
pub(crate) fn prove_file(path: &Path, hash: &str, len: u64) -> Option<Stamp> {
    match read_proved(path, hash, len, &|| false) {
        Read::Proved(stamp) => Some(stamp),
        _ => None,
    }
}

/// Whether one look ([`Stamp::at`]) still shows the plain file at `path` with the stamp `stamp`. Reads nothing.
pub(crate) fn still(path: &Path, stamp: &Stamp) -> bool {
    Stamp::at(path).as_ref() == Some(stamp)
}

/// The files that workers proved: for the bytes (hash, size) the vault-relative file and its stamp when it was read.
#[derive(Clone, Debug, Default)]
pub struct Held {
    proved: HashMap<(String, u64), (PathBuf, Stamp)>,
}

impl Held {
    /// How many files were proved (tests).
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.proved.len()
    }

    fn holds(&self, hash: &str, len: u64) -> bool {
        self.proved.contains_key(&(hash.to_string(), len))
    }

    /// The file proved for these bytes, if one `stat` still shows the stamp it had when it was read (a link, a file
    /// that is gone or one that was changed since is none). Reads nothing.
    pub(super) fn link(&self, root: &Path, hash: &str, len: u64) -> Option<PathBuf> {
        let (rel, stamp) = self.proved.get(&(hash.to_string(), len))?;
        still(&root.join(rel), stamp).then(|| rel.clone())
    }
}

/// What an import may write that a worker is asked to look for in the vault.
pub enum Wanted {
    /// a file, which is hashed in pieces
    File(PathBuf),
    /// bytes in memory
    Bytes(Vec<u8>),
    /// bytes that are made first (a clip's picture, re-encoded as it would be written)
    Make(Box<dyn FnOnce() -> Option<Vec<u8>> + Send>),
}

/// The sizes of the files the index lists below the folders an import may link, or none when the index lists nothing: a
/// cheap look (no read of any file) that tells whether [`check_held`] can find anything for a file of some size.
pub struct Sizes(std::collections::HashSet<u64>);

impl Sizes {
    pub fn of(root: &Path) -> Sizes {
        let scope = eligible::Scope::of(root);
        Sizes(index::sizes(root, &|rel| scope.allows(rel)))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether the index lists a file of `len` bytes that an import may link (a size below [`MIN_SIZE`] never).
    pub fn lists(&self, len: u64) -> bool {
        len >= MIN_SIZE && self.0.contains(&len)
    }
}

/// On a worker: look for each of `wanted` in the vault and read the candidates of the index (IMP-101) that could be
/// it. What came out is a [`Held`] for a caller on the window's thread. `step` is told how many of `wanted` were
/// done. None when `cancel` was asked for. A source that cannot be read, and a candidate that cannot be proved, are
/// left out: the import then writes its own file.
pub fn check_held(root: &Path, wanted: Vec<Wanted>, cancel: &Cancel, step: &dyn Fn(u64)) -> Option<Held> {
    let scope = eligible::Scope::of(root);
    let stop = || cancel.is_cancelled();
    let mut held = Held::default();
    for (n, w) in wanted.into_iter().enumerate() {
        if stop() {
            return None;
        }
        step(n as u64);
        let sum = match w {
            Wanted::File(path) => hash_file(&path).ok(),
            Wanted::Bytes(bytes) => Some((sha256_hex(&bytes), bytes.len() as u64)),
            Wanted::Make(make) => make().map(|bytes| (sha256_hex(&bytes), bytes.len() as u64)),
        };
        let Some((hash, len)) = sum else { continue };
        if len < MIN_SIZE || held.holds(&hash, len) {
            continue;
        }
        if let Some((rel, stamp)) = index::lookup(root, &hash, len, &|rel| scope.allows(rel), &stop) {
            held.proved.insert((hash, len), (rel, stamp));
        }
    }
    (!stop()).then_some(held)
}

/// The test hooks of the read: what it read, and a function that runs while it is under way (a change of the file
/// during the read). Per thread, so tests run side by side.
#[cfg(test)]
pub(crate) mod hooks {
    use std::cell::{Cell, RefCell};
    use std::path::Path;

    type During = Box<dyn Fn(&Path)>;

    thread_local! {
        static BYTES: Cell<u64> = const { Cell::new(0) };
        static PIECES: Cell<u64> = const { Cell::new(0) };
        static DURING: RefCell<Option<During>> = const { RefCell::new(None) };
        static NO_STAMP: Cell<bool> = const { Cell::new(false) };
    }

    pub(super) fn counted(n: u64) {
        BYTES.set(BYTES.get() + n);
        PIECES.set(PIECES.get() + 1);
    }

    /// The bytes and the pieces the reads of this thread took since [`reset`].
    pub(crate) fn read_so_far() -> (u64, u64) {
        (BYTES.get(), PIECES.get())
    }

    /// Make every stamp by path unreadable (a file system that gives none) until [`reset`].
    pub(crate) fn without_stamps() {
        NO_STAMP.set(true);
    }

    pub(super) fn no_stamp() -> bool {
        NO_STAMP.get()
    }

    /// Start counting from zero and drop the hooks.
    pub(crate) fn reset() {
        BYTES.set(0);
        PIECES.set(0);
        DURING.with_borrow_mut(|d| *d = None);
        NO_STAMP.set(false);
    }

    /// `f` runs for the next reads of this thread, after the last piece and before the file is looked at again.
    pub(crate) fn during_read(f: impl Fn(&Path) + 'static) {
        DURING.with_borrow_mut(|d| *d = Some(Box::new(f)));
    }

    pub(super) fn run_during(path: &Path) {
        DURING.with_borrow(|d| {
            if let Some(f) = d {
                f(path);
            }
        });
    }
}
