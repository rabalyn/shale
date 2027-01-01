//! Whether the folder of an open vault is still the vault (DATA-050, #1933). A vault can be unmounted, renamed, moved, removed or replaced
//! (an empty mount point, another folder) while it is open; a write must not make it again nor go into what stands there. The window
//! [`note`]s a vault it has taken in; every write into a vault asks [`check`] (through `TreeGuard::covers`), and so does the scan.
//! No window type: the command line and a background run use it too.

use crate::git::detect::{self, Inputs, Kind};
use crate::i18n::tr_args;
use std::collections::{BTreeMap, VecDeque};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

/// What [`look`] saw of a vault folder: what another folder in its place would not have.
#[derive(Clone, Debug, Default)]
pub struct Place {
    /// The system's number of the folder (`fsutil::entry_identity`).
    identity: Option<String>,
    /// The vault ID of the local history; where there is one, it alone decides.
    id: VaultId,
    /// The mount point and kind of a file system whose numbers change from one mount to the next.
    unstable: Option<(PathBuf, String)>,
    /// Some notes by their path in the vault; only for an unstable file system without a vault ID.
    known: Vec<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum VaultId {
    #[default]
    Missing,
    /// there is something in the place of the ID that cannot be read as one, at least for now
    Unreadable,
    Is(String),
}

/// The vaults the window has open, by their root (the stored form of its path).
static PLACES: Mutex<BTreeMap<PathBuf, Place>> = Mutex::new(BTreeMap::new());

#[derive(Clone, Copy)]
enum Why {
    Gone,
    Other { empty: bool },
}

struct Refusal {
    why: Why,
    /// the number and time of the folder that was refused: the slow look is not made again while it is the same
    seen: (Option<String>, Option<SystemTime>),
}

/// The vaults whose folder the last look refused.
static REFUSED: Mutex<BTreeMap<PathBuf, Refusal>> = Mutex::new(BTreeMap::new());

#[cfg(test)]
thread_local! {
    static LOOKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static SLOW: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How often [`check`] looked at the disk on this thread.
#[cfg(test)]
pub(crate) fn looks() -> u64 {
    LOOKS.with(std::cell::Cell::get)
}

/// How often [`check`] made the slow look on this thread.
#[cfg(test)]
pub(crate) fn slow_looks() -> u64 {
    SLOW.with(std::cell::Cell::get)
}

/// The words of a refusal: the error type that [`is_gone`] knows.
#[derive(Debug)]
struct Gone(String);

impl std::fmt::Display for Gone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Gone {}

/// Is this a refusal of [`check`] (the folder is gone, or another one is in its place)? The window then says it once for all buffers.
pub fn is_gone(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<Gone>())
}

fn places() -> MutexGuard<'static, BTreeMap<PathBuf, Place>> {
    PLACES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn refused() -> MutexGuard<'static, BTreeMap<PathBuf, Refusal>> {
    REFUSED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Did the last [`check`] of `root` refuse it? No look at the disk, so a frame may ask.
pub fn was_refused(root: &Path) -> bool {
    refused().contains_key(root)
}

/// Whether the last refusal of `root` was of a folder that may not be the vault at its place, and if so whether that one was empty. No look at the disk.
pub fn replaced(root: &Path) -> Option<bool> {
    match refused().get(root)?.why {
        Why::Gone => None,
        Why::Other { empty } => Some(empty),
    }
}

/// What is at `root` now. Reads the disk: for a worker thread where the folder may be slow.
pub fn look(root: &Path) -> Place {
    let id = read_id(root);
    let unstable = unstable(root);
    let known = if id == VaultId::Missing && unstable.is_some() { some_notes(root) } else { Vec::new() };
    Place { identity: crate::fsutil::entry_identity(root), id, unstable, known }
}

/// Take `place` as what the vault at `root` is from now on.
pub fn set(root: &Path, place: Place) {
    places().insert(root.to_path_buf(), place);
    refused().remove(root);
}

/// Note what is at `root` as the vault that is open there.
pub fn note(root: &Path) {
    set(root, look(root));
}

/// The vault at `root` is left: from now on [`check`] only asks for a folder.
pub fn forget(root: &Path) {
    places().remove(root);
    refused().remove(root);
}

/// Bring what is noted up to date while the folder is the same one: the vault ID may be made after the open. For a worker thread.
pub fn seen(root: &Path) {
    let Some(mut place) = places().get(root).cloned() else { return };
    if place.identity.is_none() || crate::fsutil::entry_identity(root) != place.identity {
        return;
    }
    match read_id(root) {
        id @ VaultId::Is(_) => place.id = id,
        // (an ID that cannot be read for a moment keeps what was noted: it is not taken for "there is none")
        VaultId::Unreadable => {}
        VaultId::Missing => {
            if place.id == VaultId::Missing && place.unstable.is_some() && !place.known.iter().any(|n| root.join(n).is_file()) {
                place.known = some_notes(root);
            }
        }
    }
    // (only over what was read above: another folder may have been noted during the reads)
    if let Some(noted) = places().get_mut(root).filter(|noted| noted.identity == place.identity) {
        *noted = place;
    }
}

/// May files be written into the vault at `root`? An error that names the folder when it is not there as a folder, or when another folder
/// is in the place of the noted one (what cannot be read is refused too). One look at the disk for a folder that is the noted one. The look
/// and the write that follows it are two steps: a folder that goes in between is not seen, but no write makes the root again
/// (`fsutil::make_dirs_in`).
pub fn check(root: &Path) -> io::Result<()> {
    answer(root, false)
}

/// [`check`] for a vault that the window has [`note`]d, Ok for any other `root`: a new vault, a folder that does not exist yet, the demo, a run
/// without a window. For a writer that has no `TreeGuard` to ask, and for Shale's own files in the vault (DATA-050).
pub fn check_noted(root: &Path) -> io::Result<()> {
    let noted = places().contains_key(root);
    if noted {
        check(root)
    } else {
        Ok(())
    }
}

/// [`check`] that also looks closely again at a folder it has refused before: what could not be read may be readable now. For the scan,
/// which is paced and on a worker thread; the writers between two scans take the kept answer.
pub fn check_again(root: &Path) -> io::Result<()> {
    answer(root, true)
}

fn answer(root: &Path, again: bool) -> io::Result<()> {
    #[cfg(test)]
    LOOKS.with(|n| n.set(n.get() + 1));
    let noted = places().get(root).cloned();
    let why = match noted {
        None => (!root.is_dir()).then(|| {
            refused().insert(root.to_path_buf(), Refusal { why: Why::Gone, seen: (None, None) });
            Why::Gone
        }),
        Some(noted) => compare(root, noted, again),
    };
    let Some(why) = why else {
        refused().remove(root);
        return Ok(());
    };
    let folder = root.display().to_string();
    let words = match why {
        Why::Gone => tr_args("vault-gone", &[("folder", &folder)]),
        Why::Other { .. } => tr_args("vault-replaced", &[("folder", &folder)]),
    };
    Err(io::Error::other(Gone(words)))
}

/// Why `root` is not the `noted` vault; None: it is. A refusal is kept in [`REFUSED`].
fn compare(root: &Path, noted: Place, again: bool) -> Option<Why> {
    let identity = crate::fsutil::entry_identity(root);
    if identity.is_some() && identity == noted.identity {
        return None;
    }
    let seen = (identity, std::fs::metadata(root).and_then(|m| m.modified()).ok());
    if !again && seen.0.is_some() {
        if let Some(before) = refused().get(root).filter(|r| r.seen == seen) {
            return Some(before.why);
        }
    }
    #[cfg(test)]
    SLOW.with(|n| n.set(n.get() + 1));
    let why = if !root.is_dir() {
        Why::Gone
    } else if is_the_vault(root, &noted) {
        // (not inserted anew: a vault that another thread has left meanwhile stays left)
        if let Some(place) = places().get_mut(root).filter(|place| place.identity == noted.identity) {
            place.identity = seen.0;
        }
        return None;
    } else {
        Why::Other { empty: std::fs::read_dir(root).is_ok_and(|mut entries| entries.next().is_none()) }
    };
    refused().insert(root.to_path_buf(), Refusal { why, seen });
    Some(why)
}

/// The folder at `root` has another number than the noted one: is it the vault all the same?
fn is_the_vault(root: &Path, noted: &Place) -> bool {
    // (a system that gives no numbers has nothing to compare)
    match &noted.id {
        VaultId::Is(_) => read_id(root) == noted.id,
        VaultId::Unreadable => noted.identity.is_none(),
        VaultId::Missing => noted.identity.is_none() || same_mount(noted, unstable(root).as_ref(), root),
    }
}

/// The rule for a vault without an ID: an unstable file system, the same mount, and a note that was known is there.
fn same_mount(noted: &Place, now: Option<&(PathBuf, String)>, root: &Path) -> bool {
    noted.unstable.is_some() && noted.unstable.as_ref() == now && noted.known.iter().any(|n| root.join(n).is_file())
}

/// The vault ID, read as untrusted text: a few bytes of a plain file, no link followed, only its strict form.
fn read_id(root: &Path) -> VaultId {
    let Some((folder, name)) = crate::git::history::ID_FILE.rsplit_once('/') else { return VaultId::Unreadable };
    let file = match crate::fsutil::open_in_folder_no_follow(&root.join(folder), name) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return VaultId::Missing,
        Err(_) => return VaultId::Unreadable,
    };
    let mut text = String::new();
    if !file.metadata().is_ok_and(|m| m.is_file()) || file.take(64).read_to_string(&mut text).is_err() {
        return VaultId::Unreadable;
    }
    let id = text.trim();
    if id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit()) {
        VaultId::Is(id.to_ascii_lowercase())
    } else {
        VaultId::Unreadable
    }
}

fn unstable(root: &Path) -> Option<(PathBuf, String)> {
    let at = root.canonicalize().ok()?;
    unstable_mount(&at, &Inputs::real(&at))
}

/// The mount of `at` when its folder numbers do not last: a network or FUSE file system, or FAT. An unreadable mount table gives none.
fn unstable_mount(at: &Path, inputs: &Inputs) -> Option<(PathBuf, String)> {
    const FAT: [&str; 3] = ["vfat", "exfat", "msdos"];
    let network = detect::detect(at, inputs).into_iter().find_map(|found| match found.kind {
        Kind::Network { fs, .. } => Some((found.at, fs)),
        Kind::Cloud(_) => None,
    });
    if network.is_some() {
        return network;
    }
    if let Some(mount) = inputs.mountinfo.as_deref().and_then(|m| detect::mount_of(m, at)) {
        return FAT.contains(&mount.1.as_str()).then_some(mount);
    }
    inputs.mac_fs.as_deref().filter(|fs| FAT.contains(fs)).map(|fs| (at.to_path_buf(), fs.to_string()))
}

/// A few notes of the vault, the nearest to its root first; a bounded walk that follows no link and skips hidden names.
fn some_notes(root: &Path) -> Vec<PathBuf> {
    const NOTES: usize = 8;
    const ENTRIES: usize = 2000;
    let (mut found, mut seen) = (Vec::new(), 0);
    let mut folders = VecDeque::from([PathBuf::new()]);
    while let Some(folder) = folders.pop_front() {
        let Ok(entries) = std::fs::read_dir(root.join(&folder)) else { continue };
        for entry in entries.flatten() {
            seen += 1;
            if seen > ENTRIES || found.len() == NOTES {
                return found;
            }
            let (name, Ok(kind)) = (entry.file_name(), entry.file_type()) else { continue };
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let rel = folder.join(name);
            if kind.is_dir() {
                folders.push_back(rel);
            } else if kind.is_file() && rel.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) {
                found.push(rel);
            }
        }
    }
    found
}

#[cfg(test)]
#[path = "place_tests.rs"]
mod tests;
