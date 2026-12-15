//! A file of a mail, an event or a post that is imported again (ADDON-012, OWN-019, #1396): the file of the same name is replaced, as the owner decided, but never one
//! that the person changed (an annotated PDF) without keeping it first.

use super::addon;
use std::io;
use std::path::{Path, PathBuf};

/// Save `data` as the file `name` in the folder `dir` of the item's files, replacing the file that is there:
/// * the same bytes: nothing is written;
/// * other bytes: the file that is there is copied first, as `<name> (conflict …).<ext>`, and when that copy fails the file is not replaced and the error is returned;
/// * `used` holds the names this item took in this run (a file the vault reused from the item's own folder counts, see `import`; names are compared without case, as
///   Windows and macOS see them): a second file with a name that is used is numbered (`name 2.ext`, the numbering of the vault), so two files of one
///   item never replace each other, and the same names come out every run.
///
/// Returns the vault-relative path.
pub fn save(root: &Path, dir: &Path, name: &str, data: &[u8], used: &mut Vec<String>) -> io::Result<PathBuf> {
    let abs = root.join(dir);
    crate::vault::write_path(root, &abs)?;
    std::fs::create_dir_all(&abs)?;
    let free = crate::vault_check::free_name(&addon::portable_name(name), false, |n| used.iter().any(|u| u.to_lowercase() == n.to_lowercase()));
    used.push(free.clone());
    let file = abs.join(&free);
    match std::fs::read(&file) {
        Ok(old) if old == data => return Ok(dir.join(&free)),
        Ok(old) => keep(root, &file, &old)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    crate::fsutil::write_atomic_in(root, &file, data)?;
    let _ = crate::opener::mark_downloaded(&file, None);
    Ok(dir.join(free))
}

/// The file as it is now, kept beside it under the name of a conflict copy (a copy of the same bytes that is there already is the copy).
fn keep(root: &Path, file: &Path, old: &[u8]) -> io::Result<()> {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let same = file.parent().is_some_and(|dir| {
        std::fs::read_dir(dir).into_iter().flatten().flatten().any(|f| {
            let n = f.file_name().to_string_lossy().into_owned();
            crate::conflict::original_of(&n).is_some_and(|(_, base)| base == name) && std::fs::read(f.path()).is_ok_and(|b| b == old)
        })
    });
    if same {
        return Ok(());
    }
    let copy = crate::git::conflict_name(file, &crate::git::stamp_now(), |p| p.exists());
    crate::fsutil::ensure_no_links(root, &copy).map_err(|e| io::Error::other(format!("could not keep your version as {}: {e}", copy.display())))?;
    crate::fsutil::create_new(&copy, old).map_err(|e| io::Error::other(format!("could not keep your version as {}: {e}", copy.display())))
}
