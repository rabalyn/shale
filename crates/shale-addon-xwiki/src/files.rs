//! The only module of the crate that touches a file (EXT-134, EXT-136, EXT-138; a guard in `tests/crate_rules.rs` reads the source): it **reads** the state
//! file of the earlier runs and the copies the host made in the run's input folder (both read-only, by the paths the host gave), and **writes** the output
//! folder of the run: `state.json`, `status.json`, and in the mode `files` the pages and their attachments (EXT-133). It never opens a vault file, and a
//! name it is given for a copy is a plain name of the input folder. Every read and write goes through the file crate `shale-fsio`, the one implementation
//! the program uses too (DATA-004, DATA-010, #1366): a file of the output folder appears whole or not at all, and the export never replaces a file.

use crate::push::State;
use crate::status::Status;
use std::path::{Path, PathBuf};

/// The name of the state file in the output folder (EXT-138).
pub const STATE_NAME: &str = "state.json";
/// The name of the status file in the output folder (EXT-138).
pub const STATUS_NAME: &str = "status.json";

/// The state of the earlier runs (XWIKI-003): the file the host gave back, or none (`path` empty or no file: the first push). A file that does not parse
/// as a state or cannot be read stops the push with words and nothing is renamed: the helper writes nothing in the vault, the host sets a damaged state
/// aside before the run (#1394).
pub fn read_state(path: &str) -> Result<State, String> {
    if path.is_empty() {
        return Ok(State::default());
    }
    let bytes = match shale_fsio::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(State::default()),
        Err(e) => return Err(format!("the state of the last push, {path}, cannot be read ({e}): it is left as it is and nothing was pushed")),
    };
    serde_json::from_slice(&bytes).map_err(|e| format!("the state of the last push, {path}, is not a state ({e}): it is left as it is and nothing was pushed"))
}

/// A plain name of the input folder: no separator, no `..`, no leading dot.
fn plain(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// The copy `name` the host made in the run's `input` folder.
pub fn read_copy(input: &str, name: &str) -> Result<Vec<u8>, String> {
    if !plain(name) {
        return Err("the copy of the host has no plain name".into());
    }
    shale_fsio::read(Path::new(input).join(name)).map_err(|e| format!("the copy of the host could not be read ({e})"))
}

/// `bytes` as the file `name` of the output folder, whole or not at all.
fn write_output(output: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
    shale_fsio::write_atomic(&Path::new(output).join(name), bytes).map_err(|e| format!("{name} could not be written ({e})"))
}

/// A page text that no message of the protocol can carry, written as a file of the output folder for the host to stream as the body of a request
/// (`from_output`, EXT-134): its plain name. Each call makes a new name.
pub fn write_body(output: &str, text: &str) -> Result<String, String> {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
    let name = format!("body-{}.xml", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    write_output(output, &name, text.as_bytes())?;
    Ok(name)
}

/// The name of the file the body of an upload is written as (XWIKI-175): one file for the whole run, replaced for each upload and emptied after it.
pub const UPLOAD_NAME: &str = "upload.part";

/// The body of an upload (a file in a `multipart/form-data` body, [`crate::multipart`]) as [`UPLOAD_NAME`] in the output folder, whole or not at all, for the
/// host to stream (`from_output`, EXT-134): its plain name.
pub fn write_upload(output: &str, bytes: &[u8]) -> Result<String, String> {
    write_output(output, UPLOAD_NAME, bytes)?;
    Ok(UPLOAD_NAME.to_string())
}

/// Takes the content out of the file `name` of the output folder that was written for one request (an upload, a body too big for a message), so that no copy of
/// a file of up to 50 MB stays there after it was sent, also when the request failed. This crate removes no file (EXT-136): the file is replaced by an empty
/// one, and the host removes the whole folder when the run ends.
pub fn empty_output(output: &str, name: &str) -> Result<(), String> {
    if !plain(name) {
        return Err("the file of the output folder has no plain name".into());
    }
    write_output(output, name, b"")
}

/// Leave the state of the push in the output folder, for the host to keep per vault (EXT-138).
pub fn save_state(output: &str, state: &State) -> Result<(), String> {
    // compact: the state of 20 000 pages must fit the cap of the host (EXT-138)
    let mut text = serde_json::to_string(state).map_err(|e| e.to_string())?;
    text.push('\n');
    write_output(output, STATE_NAME, text.as_bytes())
}

/// Leave the status of the notes in the output folder (EXT-138).
pub fn save_status(output: &str, status: &Status) -> Result<(), String> {
    let mut text = serde_json::to_string_pretty(status).map_err(|e| e.to_string())?;
    text.push('\n');
    write_output(output, STATUS_NAME, text.as_bytes())
}

/// A name for a file or folder of the export: nothing that Windows forbids, at most 120 characters (DEV-049).
fn portable(name: &str) -> String {
    let mapped: String = name.chars().map(|c| if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c }).collect();
    let trimmed = mapped.trim().trim_end_matches('.').chars().take(120).collect::<String>();
    if trimmed.is_empty() {
        "_".to_string()
    } else {
        trimmed
    }
}

/// The folder of a page in the export: `<output>/<Space>/<Folder>/<Note>`.
pub fn page_dir(output: &str, spaces: &[String]) -> PathBuf {
    spaces.iter().fold(PathBuf::from(output), |dir, part| dir.join(portable(part)))
}

/// Write the page as `WebHome.xwiki` below `dir` (EXT-133, XWIKI-041): the title, a blank line, the text and the line end of the file (the text has none, XWIKI-165). Never into a file that is there.
pub fn write_page(dir: &Path, title: &str, content: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("a folder of the export could not be made ({e})"))?;
    let file = dir.join("WebHome.xwiki");
    shale_fsio::create_new(&file, format!("{title}\n\n{content}\n").as_bytes()).map_err(|e| format!("WebHome.xwiki could not be written ({e})"))
}

/// Copy the copy `name` of the input folder as the attachment `attachment` below `dir`; never over a file that is there, and the attachment is there whole
/// or not at all: a copy that fails halfway (a full disk, a copy that cannot be read) leaves no file, not even a part of one (#1366).
pub fn write_attachment(dir: &Path, input: &str, name: &str, attachment: &str) -> Result<(), String> {
    if !plain(name) {
        return Err("the copy of the host has no plain name".into());
    }
    let dest = dir.join(portable(attachment));
    if dest.exists() {
        return Err(format!("{attachment} is there already: nothing is written over it"));
    }
    shale_fsio::copy_new(&Path::new(input).join(name), &dest).map_err(|e| format!("{attachment} could not be written ({e})"))
}
