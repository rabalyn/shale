//! A file of a mail, an event or a post that is imported again (ADDON-012, OWN-019, #1396): the file of the same name is replaced, as the owner decided, but never one
//! that the person changed (an annotated PDF) without keeping it first: the copy goes to the trash like every copy of a re-import (`addon::keep_before_replacing`, #1376).

use super::addon;
use std::io;
use std::path::{Path, PathBuf};

/// Save `data` as the file `name` in the folder `dir` of the item's files, replacing the file that is there:
/// * the same bytes: nothing is written;
/// * other bytes: a copy of the file that is there is in the trash first (`addon::keep_before_replacing` made it before the item began, so a copy is made here only when it
///   is not there: a name that was numbered otherwise than it was counted), and when that copy fails the file is not replaced and the error is returned;
/// * `used` holds the names this item took in this run (a file the vault reused from the item's own folder counts, see `import`; names are compared without case, as
///   Windows and macOS see them): a second file with a name that is used is numbered (`name 2.ext`, the numbering of the vault), so two files of one
///   item never replace each other, and the same names come out every run.
///
/// Returns the vault-relative path.
pub fn save(root: &Path, dir: &Path, name: &str, data: &[u8], used: &mut Vec<String>) -> io::Result<PathBuf> {
    let abs = addon::files_folder(root, dir)?;
    let free = crate::vault_check::free_name(&addon::portable_of(name), false, |n| used.iter().any(|u| u.to_lowercase() == n.to_lowercase()));
    used.push(free.clone());
    let rel = dir.join(&free);
    let file = abs.join(&free);
    match crate::fsutil::read(&file) {
        Ok(old) if old == data => return Ok(rel),
        Ok(old) => keep(root, &rel, &old)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    crate::fsutil::write_atomic_in(root, &file, data)?;
    let _ = crate::opener::mark_downloaded(&file, None);
    Ok(rel)
}

/// The file `rel` as it is now, in today's trash (it is there already when `keep_before_replacing` made the copy); an error means no copy, and nothing is replaced.
fn keep(root: &Path, rel: &Path, old: &[u8]) -> io::Result<()> {
    let day = Path::new(crate::vault::TRASH_DIR).join(crate::today::today_string());
    if crate::fsutil::read(root.join(day.join(rel))).is_ok_and(|b| b == old) {
        return Ok(());
    }
    crate::vault::copy_to_trash(root, rel).map(|_| ()).map_err(|e| io::Error::other(format!("a copy of {} could not be kept in the trash ({e}), so it was not replaced", rel.display())))
}
