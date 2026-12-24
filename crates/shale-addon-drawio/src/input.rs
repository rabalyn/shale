//! The one place the helper reads a file (DIO-090, DIO-094): the diagram the host copied into the read-only input folder of the session, and the
//! files `diagram/index` names there. The folder is the host's and read-only for the helper, but the file is still hostile input: the name is one
//! plain part, the file is opened **without a link followed** (on Unix the folder first and the file relative to it, with a FIFO or a device in the
//! place not blocking the open, `shale_fsio::open_in_folder_no_follow`), what was opened has to be a regular file (asked of the open file, not of the
//! path), and its size is looked at before the read and the read itself stops one byte past the limit. Nothing is written here.

use crate::error::Error;
use std::io::Read;
use std::path::Path;

/// Whether `name` is one plain part of a folder: not empty, at most 128 characters, no separator or drive, no control character, not `.` or `..`.
pub fn is_plain_name(name: &str) -> bool {
    !(name.is_empty() || name.chars().count() > 128 || name == "." || name == ".." || name.contains(['/', '\\', ':']) || name.chars().any(char::is_control))
}

/// The bytes of the file `name` of the folder `dir`, at most `max`. The error is a plain sentence that names no path.
pub fn read_input(dir: &Path, name: &str, max: u64) -> Result<Vec<u8>, String> {
    if !is_plain_name(name) {
        return Err("The name of the diagram file is not a plain name inside the input folder.".to_string());
    }
    let file = shale_fsio::open_in_folder_no_follow(dir, name).map_err(|_| "The diagram file cannot be opened: it is missing, a link or not a plain file.".to_string())?;
    let meta = file.metadata().map_err(|_| "The diagram file cannot be read.".to_string())?;
    if !meta.is_file() {
        return Err("The diagram file is not a plain file.".to_string());
    }
    let too_large = || Error::FileTooLarge { limit: usize::try_from(max).unwrap_or(usize::MAX) }.to_string();
    if meta.len() > max {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    file.take(max.saturating_add(1)).read_to_end(&mut bytes).map_err(|_| "The diagram file cannot be read.".to_string())?;
    if bytes.len() as u64 > max {
        return Err(too_large());
    }
    Ok(bytes)
}
