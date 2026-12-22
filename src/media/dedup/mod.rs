//! The same file once (ADR-0063, IMP-099 to IMP-107): the one place every writer of a media file asks before it
//! writes. A vault-wide index of the SHA-256 of its media files ([`index`]) says whether the vault holds the
//! bytes already; when it does, nothing is written and the note links the existing file with the source's own
//! file name as the text of the link ([`LinkStyle::link`], IMP-103).
//!
//! What a writer calls:
//! - [`store`] with the bytes it would write, [`store_file`] with a file it would copy: it hashes the bytes, looks
//!   them up (a file below [`MIN_SIZE`] is not looked up, IMP-106; only a file below the media folder or the
//!   addons folder is linked, IMP-107), and runs the writer's own `write` only when the vault holds no copy. The
//!   answer says which: [`Stored`]. **A file is linked only after its bytes were read** (IMP-101, [`proof`]), and
//!   that read takes time, so the caller says in [`Reuse`] how it looks: [`Reuse::Read`] reads the candidates here
//!   (a worker, the command line), [`Reuse::Held`] links what a worker proved before ([`check_held`]) after one
//!   `stat`, and [`Reuse::Never`], the default, writes its own file. The window's thread never reads a candidate.
//! - [`sha256_hex`] and [`hash_file`] hash bytes and a file; the cleanup of a file that other notes link to uses them
//!   to check a copy.
//! - [`record`] lists a file that was written some other way; [`observe`] takes the vault scan's list of files (the
//!   watcher's changes of files that other programs added, changed, renamed or deleted); [`build`] reads the
//!   media of the vault into the index, as the busy task `media-hash-index` of the window.
//!
//! Notes are never indexed, and the index lists existing files too, so a new import can reuse an old copy (IMP-105).

mod eligible;
mod index;
mod proof;
#[cfg(test)]
mod tests;

pub(crate) use eligible::display_text;
pub use eligible::LinkStyle;
#[cfg(test)]
pub(crate) use index::is_complete;
pub(crate) use index::{build, file_in, flush, observe, record, reset, set_written, wants_build, written, Built, Wrote};
#[cfg(test)]
pub(crate) use proof::hooks;
pub use proof::{check_held, Held, Reuse, Sizes, Wanted};
pub(crate) use proof::{prove_file, still, Stamp};

use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// A file below this size is not looked up and not listed (IMP-106): a signature icon, a tracking pixel.
pub const MIN_SIZE: u64 = 4096;

/// What a writer got from [`store`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stored {
    /// the writer wrote a file: its vault-relative path
    New(PathBuf),
    /// the vault holds these bytes already, nothing was written: the existing file's vault-relative path
    Reused(PathBuf),
}

impl Stored {
    pub fn rel(&self) -> &Path {
        match self {
            Stored::New(rel) | Stored::Reused(rel) => rel,
        }
    }
}

/// The SHA-256 of bytes as lower case hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    crate::digest::sha256_hex(bytes)
}

/// The SHA-256 of a file as lower case hex, read in pieces, and the number of bytes it has.
pub fn hash_file(path: &Path) -> io::Result<(String, u64)> {
    let mut file = crate::fsutil::open_read(path)?;
    let mut context = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
    let mut buf = vec![0u8; 64 * 1024];
    let mut len = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        context.update(&buf[..n]);
        len += n as u64;
    }
    Ok((context.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect(), len))
}

/// Whether the vault-relative `rel` is a file the index lists: anything but a note, a drawing or a base (a note is
/// never deduplicated, ADR-0063 §1).
fn is_media_path(rel: &Path) -> bool {
    !matches!(crate::vault::kind_of(rel), crate::vault::FileKind::Note | crate::vault::FileKind::Drawing | crate::vault::FileKind::Base)
}

/// The vault-relative path of a file in the vault at `root` that holds the bytes with this `hash` and `len`, and
/// that an import may link (IMP-101, IMP-107): found as `reuse` says. [`Reuse::Read`] reads the candidate (never on
/// the window's thread), [`Reuse::Held`] looks at one `stat`, [`Reuse::Never`] finds none.
pub(crate) fn find(root: &Path, hash: &str, len: u64, reuse: &Reuse) -> Option<PathBuf> {
    if len < MIN_SIZE {
        return None;
    }
    match reuse {
        Reuse::Never => None,
        Reuse::Held(held) => held.link(root, hash, len),
        Reuse::Read => {
            let rules = eligible::Scope::of(root);
            index::lookup(root, hash, len, &|rel| rules.allows(rel), &|| false).map(|(rel, _)| rel)
        }
    }
}

/// Write `data` with `write`, unless the vault holds a file with these bytes (IMP-102) and `reuse` finds it: then
/// nothing is written and that file's path comes back as [`Stored::Reused`]. `write` is the writer's own way (its
/// name, its place) and gives the vault-relative path it wrote; that file is added to the index. Hashes the bytes that
/// would be stored.
pub fn store(root: &Path, data: &[u8], reuse: &Reuse, write: impl FnOnce() -> io::Result<PathBuf>) -> io::Result<Stored> {
    let len = data.len() as u64;
    if len < MIN_SIZE || matches!(reuse, Reuse::Never) {
        return write_new(root, write);
    }
    if let Some(rel) = find(root, &sha256_hex(data), len, reuse) {
        return Ok(Stored::Reused(rel));
    }
    let rel = write()?;
    record(root, &rel);
    Ok(Stored::New(rel))
}

/// [`store`] for a file that is copied: `src` is hashed in pieces, never read into memory.
pub fn store_file(root: &Path, src: &Path, reuse: &Reuse, write: impl FnOnce() -> io::Result<PathBuf>) -> io::Result<Stored> {
    if matches!(reuse, Reuse::Never) {
        return write_new(root, write);
    }
    let (hash, len) = hash_file(src)?;
    if let Some(rel) = find(root, &hash, len, reuse) {
        return Ok(Stored::Reused(rel));
    }
    let rel = write()?;
    record(root, &rel);
    Ok(Stored::New(rel))
}

/// The writer's own file, with no look at the vault's; it is listed in the index (a file below [`MIN_SIZE`] is not, IMP-106).
fn write_new(root: &Path, write: impl FnOnce() -> io::Result<PathBuf>) -> io::Result<Stored> {
    let rel = write()?;
    record(root, &rel);
    Ok(Stored::New(rel))
}
