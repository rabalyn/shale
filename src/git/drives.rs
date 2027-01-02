//! The folders inside a vault that are a drive or a share of their own (SYNC-264, #1933): when one of them is away, git sees all its files as deleted, and
//! a sync would push that. So each sync that ended well, and each step of the file history that committed, notes which folders with tracked files lie on another file system than the folder around them. A
//! noted folder that is gone, that lies on the file system around it now (an empty mount point), or that is a drive and holds nothing (connected but empty) stops the sync, and a
//! history step leaves its files alone.
//!
//! The note is in Shale's data folder of this computer, one small file per vault: another computer has other drives, so it is never in the vault. The person
//! can say once that a folder is meant to go ([`drop_folder`]): it is noted no more, and the next sync takes the files that are not in it for deleted.

use super::{names, Git};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
struct Noted {
    /// The canonical path of the vault.
    path: String,
    /// The folders, vault-relative ([`names::key`]).
    folders: BTreeSet<String>,
}

/// The canonical path of the vault, and the file of its note.
fn file_of(vault: &Path) -> io::Result<(String, PathBuf)> {
    let data = crate::userdirs::data_dir().ok_or_else(|| io::Error::other("there is no data folder"))?;
    let path = crate::known_vaults::canonical(vault).to_string_lossy().into_owned();
    let file = data.join("shale").join("git-drives").join(super::known::record_name(&path));
    Ok((path, file))
}

fn read(vault: &Path) -> io::Result<BTreeSet<String>> {
    // without a data folder nothing was ever noted
    let Ok((path, file)) = file_of(vault) else { return Ok(BTreeSet::new()) };
    let text = match crate::fsutil::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(e) => return Err(e),
    };
    let noted: Noted = serde_json::from_str(&text).map_err(|e| io::Error::other(format!("{}: {e}", file.display())))?;
    Ok(if noted.path == path { noted.folders } else { BTreeSet::new() })
}

fn write(vault: &Path, folders: BTreeSet<String>) -> io::Result<()> {
    let (path, file) = file_of(vault)?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string(&Noted { path, folders }).map_err(io::Error::other)?;
    crate::fsutil::write_atomic_private(&file, text.as_bytes())
}

/// What names the file system the folder `dir` lies on; None when it is no folder, or the system cannot say.
fn file_system(dir: &Path) -> Option<String> {
    if !std::fs::symlink_metadata(dir).ok()?.is_dir() {
        return None;
    }
    #[cfg(test)]
    if let Some(drive) = testing::drive_of(dir) {
        return Some(drive);
    }
    // `unix:<device>:<inode>`, `win:<volume>:<index>`
    crate::fsutil::entry_identity(dir)?.split(':').nth(1).map(str::to_string)
}

/// Whether `dir` lies on another file system than the folder it is in.
fn is_drive(dir: &Path) -> bool {
    let around = dir.parent().and_then(file_system);
    file_system(dir).is_some_and(|own| around.is_some_and(|a| a != own))
}

/// What a system puts on a drive by itself, in lower case (beside `.Trash-<number>`): a drive that holds nothing else is empty.
const SYSTEM_ENTRIES: [&str; 10] = ["lost+found", ".trash", ".trashes", "system volume information", "$recycle.bin", ".fseventsd", ".spotlight-v100", ".documentrevisions-v100", ".temporaryitems", ".ds_store"];

fn system_entry(name: &OsStr) -> bool {
    let name = name.to_string_lossy().to_lowercase();
    SYSTEM_ENTRIES.contains(&name.as_str()) || name.strip_prefix(".trash-").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `dir` holds nothing of the person's. A folder that cannot be listed is not known to hold anything.
fn is_empty(dir: &Path) -> bool {
    let Ok(mut entries) = std::fs::read_dir(dir) else { return true };
    entries.all(|entry| match entry {
        Ok(entry) => system_entry(&entry.file_name()),
        Err(_) => false,
    })
}

/// The noted folders of the vault that are away now, vault-relative: not on a file system of their own, or a drive that holds nothing of the person's (also one that
/// cannot be listed). The writers ask only the first question ([`refuse_write`]): nothing is hidden by a write on a drive that is empty. An error: the note is there and
/// cannot be read, so nobody can say.
pub fn away(vault: &Path) -> Result<Vec<PathBuf>, String> {
    let noted = read(vault).map_err(|e| format!("Shale could not read which folders of this vault are drives of their own ({e}): nothing was committed or sent"))?;
    let absent = |rel: &PathBuf| !is_drive(&vault.join(rel)) || is_empty(&vault.join(rel));
    Ok(noted.iter().filter_map(|key| names::path_of_key(key)).filter(absent).collect())
}

/// Whether `folder`, one that is away, is a drive that is connected and holds nothing.
pub(crate) fn connected_but_empty(vault: &Path, folder: &Path) -> bool {
    let dir = vault.join(folder);
    is_drive(&dir) && is_empty(&dir)
}

/// [`away`] for a look that must not take a missing file for one that is not there (CHAT-586): the vault folder itself (an empty path) when nobody can say.
pub(crate) fn not_seen(vault: &Path) -> Vec<PathBuf> {
    away(vault).unwrap_or_else(|_| vec![PathBuf::new()])
}

/// Why nothing goes on while `folders` are away, and the two ways out; None when there are none.
pub fn refusal(vault: &Path, folders: &[PathBuf]) -> Option<String> {
    let folder = folders.first()?;
    let first = names::show(folder);
    let ways = ways_on(&first);
    let state = if connected_but_empty(vault, folder) { "is connected but empty" } else { "is away now" };
    let more = if folders.len() > 1 { format!(" ({} such folders are away or empty)", folders.len()) } else { String::new() };
    Some(format!("the folder \"{first}\" of this vault is a drive or share of its own and {state}{more}, so its files look deleted: nothing was committed or sent. {ways}"))
}

/// The two ways out while the folder `first` is away.
fn ways_on(first: &str) -> String {
    format!("Connect it again. If the folder is meant to go, or is a plain folder now, say so once: Settings → Add-ons → Sync → \"It is meant to go\", or shale sync drop-folder \"{first}\"")
}

/// An error while `path` (inside the vault `root`) is a noted folder that is away, or lies below one: a write there would go to the disk underneath
/// (DATA-064). A path outside `root` is fine.
pub(crate) fn refuse_write(root: &Path, path: &Path) -> io::Result<()> {
    refuse_in(root, path, false)
}

/// [`refuse_write`] for a move, a rename or a delete of `path`: refused too while an away folder lies below `path`, whose place would be lost.
pub(crate) fn refuse_move(root: &Path, path: &Path) -> io::Result<()> {
    refuse_in(root, path, true)
}

/// The note is asked first and the disk only for a noted folder that matches. A note that cannot be read stops nothing: saving must go on.
fn refuse_in(root: &Path, path: &Path, around: bool) -> io::Result<()> {
    let Ok(rel) = path.strip_prefix(root) else { return Ok(()) };
    let Ok(noted) = read(root) else { return Ok(()) };
    let met = |folder: &PathBuf| (rel.starts_with(folder) || (around && folder.starts_with(rel))) && !is_drive(&root.join(folder));
    let Some(folder) = noted.iter().filter_map(|key| names::path_of_key(key)).find(met) else { return Ok(()) };
    let name = names::show(&folder);
    let ways = ways_on(&name);
    Err(io::Error::other(format!("the folder \"{name}\" of this vault is a drive or share of its own and is away now, so nothing was written there. {ways}")))
}

/// [`away`] and [`refusal`] for a run that has nothing else to do with the folders.
pub fn check(vault: &Path) -> Result<(), String> {
    refusal(vault, &away(vault)?).map_or(Ok(()), Err)
}

/// Called right after `git add` took everything and before the commit: a drive that went meanwhile is no deletion. What was staged for it is taken back.
pub(crate) fn check_staged(git: &Git, vault: &Path) -> Result<(), String> {
    let absent = away(vault)?;
    let Some(why) = refusal(vault, &absent) else { return Ok(()) };
    let specs: Vec<OsString> = absent.iter().map(|p| names::literal(p)).collect();
    let mut args: Vec<&OsStr> = ["reset", "--quiet", "--"].iter().map(OsStr::new).collect();
    args.extend(specs.iter().map(OsString::as_os_str));
    git.ok(vault, &args)?;
    Err(why)
}

/// Whether a note of the vault's drives was made already, also one that names none.
pub(crate) fn noted(vault: &Path) -> bool {
    file_of(vault).is_ok_and(|(_, file)| file.exists())
}

/// A sync committed or ended well, or a history step committed: note the folders that hold tracked files and are drives of their own. A noted folder that is away now stays noted
/// (only [`drop_folder`] takes it out), also while new ones are added.
pub(crate) fn note(git: &Git, vault: &Path) -> Result<(), String> {
    note_listed(vault, || Ok(git.ok(vault, &["ls-files", "-z"].map(OsStr::new))?.stdout))
}

/// [`note`] with the tracked files as `git ls-files -z` of the vault's repository or of its separate history gives them.
pub(crate) fn note_listed(vault: &Path, tracked: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<(), String> {
    #[cfg(test)]
    testing::LISTED.with(|n| n.set(n.get() + 1));
    let listed = tracked()?;
    let mut folders: BTreeSet<PathBuf> = BTreeSet::new();
    for file in names::paths(&listed)? {
        // what the system keeps on a drive does not make it one with files, or a drive that was emptied on purpose would be noted again
        if file.components().any(|c| system_entry(c.as_os_str())) {
            continue;
        }
        for dir in file.ancestors().skip(1).filter(|d| !d.as_os_str().is_empty()) {
            // the folders around a known one are known too
            if !folders.insert(dir.to_path_buf()) {
                break;
            }
        }
    }
    let told = |e: io::Error| format!("could not note which folders are drives of their own: {e}");
    let before = read(vault).map_err(told)?;
    // (an empty drive is noted only when it was before: git still lists the files of one the person just said is meant to go, until a commit takes them out)
    let to_note = |rel: &PathBuf| is_drive(&vault.join(rel)) && (before.contains(&names::key(rel)) || !is_empty(&vault.join(rel)));
    let mut drives: BTreeSet<String> = folders.iter().filter(|rel| to_note(rel)).map(|rel| names::key(rel)).collect();
    // asked after the listing, so that a drive that went while git listed does not drop out; a folder that is there as a drive and holds no tracked file does
    drives.extend(before.iter().filter(|key| names::path_of_key(key).is_some_and(|rel| !is_drive(&vault.join(rel)))).cloned());
    if !noted(vault) || drives != before {
        write(vault, drives).map_err(told)?;
    }
    Ok(())
}

/// The person says that `folder`, which is away or empty, is meant to go: the files that are not in it count as deleted from now on.
pub fn drop_folder(vault: &Path, folder: &Path) -> Result<(), String> {
    if !away(vault)?.iter().any(|f| f == folder) {
        return Err(format!("\"{}\" is not a drive or share of this vault that is away or empty: there is nothing to say about it", names::show(folder)));
    }
    let told = |e: io::Error| format!("could not remember that the folder is meant to go: {e}");
    let mut noted = read(vault).map_err(told)?;
    noted.remove(&names::key(folder));
    write(vault, noted).map_err(told)
}

/// A test cannot mount a drive: it says that a folder is one.
#[cfg(test)]
pub(crate) mod testing {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    thread_local! {
        /// How often the tracked files were listed for a note, on this thread.
        pub(crate) static LISTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    static DRIVES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

    /// The vault has no note yet.
    pub(crate) fn forget(vault: &Path) {
        std::fs::remove_file(super::file_of(vault).unwrap().1).unwrap();
    }

    /// The folder `dir` is a drive of its own, until [`unmount`].
    pub(crate) fn mount(dir: &Path) {
        DRIVES.lock().unwrap().push(dir.to_path_buf());
    }

    pub(crate) fn unmount(dir: &Path) {
        DRIVES.lock().unwrap().retain(|d| d != dir);
    }

    /// `folder` (with `/`) of `vault` is noted as a drive of its own and then taken away: its empty mount point stays (DATA-064).
    pub(crate) fn away_drive(vault: &Path, folder: &str) {
        let dir = folder.split('/').fold(vault.to_path_buf(), |p, part| p.join(part));
        std::fs::create_dir_all(&dir).unwrap();
        mount(&dir);
        // (an empty drive is not noted)
        let on_it = dir.join("on the drive");
        std::fs::write(&on_it, b"x").unwrap();
        super::note_listed(vault, || Ok(format!("{folder}/a.md\0").into_bytes())).unwrap();
        std::fs::remove_file(&on_it).unwrap();
        unmount(&dir);
    }

    /// The note of `vault` can no longer be read.
    pub(crate) fn garble(vault: &Path) {
        std::fs::write(super::file_of(vault).unwrap().1, b"{ not json").unwrap();
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn is_drive(dir: &Path) -> bool {
        super::is_drive(dir)
    }

    pub(super) fn drive_of(dir: &Path) -> Option<String> {
        DRIVES.lock().unwrap().iter().filter(|d| dir.starts_with(d)).max_by_key(|d| d.components().count()).map(|d| d.display().to_string())
    }
}
