//! The one place the helper writes a file (DIO-091, DIO-094): the display lists and the pictures of a session, as **new** files of the output folder
//! the host named. A file is made with `shale_fsio::create_new_scratch`: it appears complete or not at all, an existing name (a file, a link, anything)
//! is an error and never replaced or followed, and the name is one plain part, so nothing can land outside the folder. The helper never removes or
//! moves a file: the host removes the folder with the session (EXT-359). Reading back a picture it wrote itself (to tell an equal one) opens it
//! without a link followed.

use crate::input::is_plain_name;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::Path;

/// The output folder of a session is a folder (not a link in its place).
pub fn check_folder(dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() => Ok(()),
        _ => Err("The output folder of the diagram is not a folder.".to_string()),
    }
}

/// Makes the new file `name` in `dir` with `bytes`; an existing file of that name is an error.
pub fn write_new(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    if !is_plain_name(name) {
        return Err("A file name for the output folder is not a plain name.".to_string());
    }
    shale_fsio::create_new_scratch(&dir.join(name), bytes).map_err(|e| match e.kind() {
        ErrorKind::AlreadyExists => "The output folder already has a file of the name the add-on needs.".to_string(),
        kind => format!("A file could not be written to the output folder ({kind})."),
    })
}

/// Whether the file `name` of `dir` holds exactly `bytes`: opened without a link followed, a regular file of the same size, read no further than that.
pub fn has_content(dir: &Path, name: &str, bytes: &[u8]) -> bool {
    let Ok(file) = shale_fsio::open_in_folder_no_follow(dir, name) else { return false };
    let Ok(meta) = file.metadata() else { return false };
    let len = bytes.len() as u64;
    if !meta.is_file() || meta.len() != len {
        return false;
    }
    let mut read = Vec::with_capacity(bytes.len());
    file.take(len.saturating_add(1)).read_to_end(&mut read).is_ok() && read == bytes
}
