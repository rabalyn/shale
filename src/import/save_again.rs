//! A file of a mail, an event or a post that is imported again (ADDON-012, OWN-019, #1396): the file of the same name is replaced, as the owner decided, but never one
//! that the person changed (an annotated PDF) without keeping it first: the copy goes to the trash like every copy of a re-import (`addon::keep_before_replacing`, #1376).

use super::addon;
use crate::git::TreeGuard;
use std::io;
use std::path::{Path, PathBuf};

/// Save `data` as the file `name` in the folder `dir` of the item's files, replacing the file that is there:
/// * the same bytes: nothing is written;
/// * other bytes: a copy of the file that is there is in the trash first (`addon::keep_before_replacing` made it before the item began, so a copy is made here only when it
///   is not there: a name that was numbered otherwise than it was counted), and when that copy fails the file is not replaced and the error is returned;
/// * the file is replaced only if it still holds the bytes that the copy was made of (`vault::write_file_bytes`, #1433): when another program saved it meanwhile its version
///   stays, **it** is copied to the trash too and the file is looked at again, at most `NOTE_TRIES` times in all, then it is an error and the file is as that program left it;
/// * not there: made only if it is still not there (a file that appears meanwhile is looked at again); deleted meanwhile: made again, the import brings the file;
/// * `used` holds the names this item took in this run (a file the vault reused from the item's own folder counts, see `import`; names are compared without case, as
///   Windows and macOS see them): a second file with a name that is used is numbered (`name 2.ext`, the numbering of the vault), so two files of one
///   item never replace each other, and the same names come out every run. The name is taken once, not once per try.
///
/// Returns the vault-relative path.
pub fn save(tree: &TreeGuard, root: &Path, dir: &Path, name: &str, data: &[u8], used: &mut Vec<String>) -> io::Result<PathBuf> {
    let abs = addon::files_folder(root, dir)?;
    let free = addon::free_name_with(&addon::portable_of(name), |n| used.iter().any(|u| u.to_lowercase() == n.to_lowercase()));
    used.push(free.clone());
    let rel = dir.join(&free);
    let file = abs.join(&free);
    for _ in 0..crate::vault::NOTE_TRIES {
        let read = match crate::fsutil::read(&file) {
            Ok(old) if old == data => return Ok(rel),
            Ok(old) => {
                keep(tree, root, &rel, &old)?;
                Some(old)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        match crate::vault::write_file_bytes(tree, root, &rel, read.as_deref(), data) {
            Ok(crate::vault::BytesWrite::Written) => {
                let _ = crate::opener::mark_downloaded(&file, None);
                return Ok(rel);
            }
            Ok(crate::vault::BytesWrite::Changed { .. }) => {}
            // deleted meanwhile: the import brings the file, so it is made again at the next look
            Err(e) if read.is_some() && e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other(format!("{} was changed by another program again and again; it was not replaced", rel.display())))
}

/// The file `rel` as it is now, in today's trash (it is there already when `keep_before_replacing` made the copy); an error means no copy, and nothing is replaced.
fn keep(tree: &TreeGuard, root: &Path, rel: &Path, old: &[u8]) -> io::Result<()> {
    let day = Path::new(crate::vault::TRASH_DIR).join(crate::today::today_string());
    if crate::fsutil::read(root.join(day.join(rel))).is_ok_and(|b| b == old) {
        return Ok(());
    }
    crate::vault::copy_to_trash(tree, root, rel).map(|_| ()).map_err(|e| io::Error::other(format!("a copy of {} could not be kept in the trash ({e}), so it was not replaced", rel.display())))
}
