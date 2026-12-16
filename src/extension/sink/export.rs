//! The mode `files` of a run (EXT-133): `shale export <alias> <out>` is a run in which the helper writes what it would send into its output folder
//! and the host copies that folder to the folder the person named, reading no network. The helper never sees `<out>`; the host never overwrites a
//! file there, and a link in the output folder is not followed (the helper is hostile input, EXT-136).

use std::path::Path;

/// Copy the folders and plain files of `from` below `to` (made when it is not there), never over a file that is there. How many files were copied.
pub fn copy_output(from: &Path, to: &Path) -> Result<usize, String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{} could not be made ({e})", to.display()))?;
    let mut copied = 0;
    let entries = std::fs::read_dir(from).map_err(|e| format!("the output of the add-on could not be read ({e})"))?;
    for entry in entries.flatten() {
        let (src, dest) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type().map_err(|e| format!("{} could not be read ({e})", dest.display()))?;
        if kind.is_symlink() {
            return Err(format!("{} is a link: the output of the add-on is not copied", entry.file_name().to_string_lossy()));
        }
        if kind.is_dir() {
            copied += copy_output(&src, &dest)?;
        } else if kind.is_file() {
            crate::fsutil::copy_new(&src, &dest).map_err(|e| format!("{} could not be written ({e}): nothing is written over a file that is there", dest.display()))?;
            copied += 1;
        }
    }
    Ok(copied)
}
