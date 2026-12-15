//! The only module of the crate that touches a file (EXT-134, EXT-136, EXT-138; a guard in `tests/crate_rules.rs` reads the source): it **reads** the state
//! file of the earlier runs and the copies the host made in the run's input folder (both read-only, by the paths the host gave), and **writes** the output
//! folder of the run: `state.json`, `status.json`, and in the mode `files` the pages and their attachments (EXT-133). It never opens a vault file, and a
//! name it is given for a copy is a plain name of the input folder.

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
    let bytes = match std::fs::read(path) {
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
    std::fs::read(Path::new(input).join(name)).map_err(|e| format!("the copy of the host could not be read ({e})"))
}

/// `bytes` as the file `name` of the output folder, whole or not at all.
fn write_output(output: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
    let dir = Path::new(output);
    let temp = dir.join(format!("{name}.part"));
    std::fs::write(&temp, bytes).and_then(|()| std::fs::rename(&temp, dir.join(name))).map_err(|e| format!("{name} could not be written ({e})"))
}

/// A page text that no message of the protocol can carry, written as a file of the output folder for the host to stream as the body of a request
/// (`from_output`, EXT-134): its plain name. Each call makes a new name.
pub fn write_body(output: &str, text: &str) -> Result<String, String> {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
    let name = format!("body-{}.xml", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    write_output(output, &name, text.as_bytes())?;
    Ok(name)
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

/// Write the page as `WebHome.xwiki` below `dir` (EXT-133, XWIKI-041): the title, a blank line, the text. Never into a file that is there.
pub fn write_page(dir: &Path, title: &str, content: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("a folder of the export could not be made ({e})"))?;
    let file = dir.join("WebHome.xwiki");
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&file).map_err(|e| format!("WebHome.xwiki could not be written ({e})"))?;
    std::io::Write::write_all(&mut f, format!("{title}\n\n{content}").as_bytes()).map_err(|e| format!("WebHome.xwiki could not be written ({e})"))
}

/// Copy the copy `name` of the input folder as the attachment `attachment` below `dir`; never over a file that is there.
pub fn write_attachment(dir: &Path, input: &str, name: &str, attachment: &str) -> Result<(), String> {
    if !plain(name) {
        return Err("the copy of the host has no plain name".into());
    }
    let dest = dir.join(portable(attachment));
    if dest.exists() {
        return Err(format!("{attachment} is there already: nothing is written over it"));
    }
    std::fs::copy(Path::new(input).join(name), &dest).map(|_| ()).map_err(|e| format!("{attachment} could not be written ({e})"))
}
