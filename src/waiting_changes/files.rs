//! Where the files are, reading them (bounded, plain files only) and giving numbers.

use super::model::{cut, Change, Error, Listing, Unreadable, Why, MAX_FILE, MAX_NAME, MAX_TEXT, VERSION};
use crate::fsutil;
use serde_json::Value;
use std::ffi::{OsStr, OsString};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub(super) const LOCK: &str = "lock";
pub(super) const TRASH: &str = "trash";
/// Beyond this, the folder name of an owner or account is a digest.
const LONGEST_PLAIN: usize = 60;
/// So many number files below the newest stay: a listing made while others add may miss the newest.
pub(super) const KEPT_CLAIMS: u64 = 64;

pub(super) fn io_error(e: io::Error) -> Error {
    Error::Io(cut(&e.to_string(), MAX_TEXT).0)
}

/// A folder name for an owner or account that is the same on every system: only lower case letters,
/// digits, `-` and `_xx` for every other byte, so names that differ in case stay apart. The prefix
/// keeps it from being a device name of Windows, `lock` or `trash`.
pub(super) fn folder_name(name: &str) -> String {
    let mut plain = String::new();
    for b in name.bytes() {
        match b {
            b'a'..=b'z' | b'0'..=b'9' | b'-' => plain.push(char::from(b)),
            _ => plain.push_str(&format!("_{b:02x}")),
        }
    }
    if plain.len() <= LONGEST_PLAIN {
        format!("n-{plain}")
    } else {
        format!("h-{}", crate::digest::sha256_hex(name.as_bytes()))
    }
}

/// The folder names of an owner and an account.
pub(super) fn parts(owner: &str, account: &str) -> Result<[String; 2], Error> {
    if [owner, account].iter().any(|n| n.is_empty() || n.len() > MAX_NAME) {
        return Err(Error::Invalid);
    }
    Ok([folder_name(owner), folder_name(account)])
}

/// Whether a folder is at `path`. Below the folder of the caller (`follow` false) a link is none.
fn is_folder(path: &Path, follow: bool) -> Result<bool, Error> {
    let found = if follow { std::fs::metadata(path) } else { std::fs::symlink_metadata(path) };
    match found {
        Ok(m) if m.is_dir() && (follow || !fsutil::is_link(&m)) => Ok(true),
        Ok(_) => Err(Error::NotAFolder(path.to_path_buf())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(io_error(e)),
    }
}

/// The folder `parts` below `root`, or `None` when it is not there yet.
pub(super) fn existing_folder(root: &Path, parts: &[&str]) -> Result<Option<PathBuf>, Error> {
    let mut at = root.to_path_buf();
    if !is_folder(&at, true)? {
        return Ok(None);
    }
    for part in parts {
        at.push(part);
        if !is_folder(&at, false)? {
            return Ok(None);
        }
    }
    Ok(Some(at))
}

/// The folder `parts` below `root`, made for the owner only where it is missing.
pub(super) fn made_folder(root: &Path, parts: &[&str]) -> Result<PathBuf, Error> {
    let mut at = root.to_path_buf();
    make_one(&at, true)?;
    for part in parts {
        at.push(part);
        make_one(&at, false)?;
    }
    Ok(at)
}

fn make_one(path: &Path, follow: bool) -> Result<(), Error> {
    if !is_folder(path, follow)? {
        fsutil::ensure_private_dir(path).map_err(io_error)?;
        if let Some(parent) = path.parent() {
            fsutil::sync_folder(parent);
        }
    }
    Ok(())
}

/// The bytes of a plain file of at most [`MAX_FILE`] bytes; `None` when nothing is there.
pub(super) fn read_bytes(path: &Path) -> Result<Option<Vec<u8>>, Why> {
    let failed = |e: io::Error| Why::Io(cut(&e.to_string(), MAX_TEXT).0);
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(e)),
    };
    if fsutil::is_link(&meta) {
        return Err(Why::Link);
    }
    if !meta.is_file() {
        return Err(Why::NotAFile);
    }
    if meta.len() > MAX_FILE as u64 {
        return Err(Why::TooBig);
    }
    let file = match fsutil::open_plain_file(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(failed(e)),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE as u64 + 1).read_to_end(&mut bytes).map_err(failed)?;
    if bytes.len() > MAX_FILE {
        return Err(Why::TooBig);
    }
    Ok(Some(bytes))
}

/// The change in `bytes`, if it is one of this version that belongs where it was found.
pub(super) fn parse(bytes: &[u8], number: u64, owner: &str, account: &str) -> Result<Change, Why> {
    let any: Value = serde_json::from_slice(bytes).map_err(|_| Why::Damaged)?;
    match any.get("version").and_then(Value::as_u64) {
        Some(v) if v == u64::from(VERSION) => {}
        Some(v) if v > u64::from(VERSION) => return Err(Why::Newer),
        _ => return Err(Why::Damaged),
    }
    let change: Change = serde_json::from_slice(bytes).map_err(|e| {
        // a field or state this program does not know would be lost by a rewrite
        let text = e.to_string();
        if text.contains("unknown field") || text.contains("unknown variant") {
            Why::Newer
        } else {
            Why::Damaged
        }
    })?;
    if change.number != number || change.owner != owner || change.account != account {
        return Err(Why::WrongPlace);
    }
    Ok(change)
}

/// The bytes of `change`, only if they give back exactly `change`.
pub(super) fn encode(change: &Change) -> Result<Vec<u8>, Error> {
    let bytes = serde_json::to_vec(change).map_err(|_| Error::NotExact)?;
    if bytes.len() > MAX_FILE {
        return Err(Error::TooBig);
    }
    match serde_json::from_slice::<Change>(&bytes) {
        Ok(back) if back == *change => Ok(bytes),
        _ => Err(Error::NotExact),
    }
}

/// The number in a name such as `7.json`; only the one spelling that this module writes.
fn number_of(name: &str, ending: &str) -> Option<u64> {
    let stem = name.strip_suffix(ending)?;
    let number: u64 = stem.parse().ok()?;
    (number > 0 && number.to_string() == stem).then_some(number)
}

/// The names in `dir` that are not hidden (temporary files of a write are). Never a part of them.
fn entries(dir: &Path) -> Result<Vec<OsString>, Error> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(io_error)? {
        let name = entry.map_err(io_error)?.file_name();
        if !name.to_string_lossy().starts_with('.') {
            names.push(name);
        }
    }
    Ok(names)
}

fn is_change_name(name: &OsStr) -> bool {
    name.to_string_lossy().to_ascii_lowercase().ends_with(".json")
}

/// What the file `name` of an account's folder is; `None` when it went away meanwhile.
fn inspect(dir: &Path, name: &OsStr, owner: &str, account: &str) -> Result<Option<Change>, Why> {
    let number = name.to_str().and_then(|n| number_of(n, ".json")).ok_or(Why::BadName)?;
    match read_bytes(&dir.join(name))? {
        Some(bytes) => parse(&bytes, number, owner, account).map(Some),
        None => Ok(None),
    }
}

pub(super) fn load(dir: &Path, owner: &str, account: &str) -> Result<Listing, Error> {
    let mut found = Listing::default();
    for name in entries(dir)?.iter().filter(|n| is_change_name(n)) {
        match inspect(dir, name, owner, account) {
            Ok(Some(change)) => found.changes.push(change),
            Ok(None) => {}
            Err(why) => found.unreadable.push(Unreadable { path: dir.join(name), why }),
        }
    }
    found.changes.sort_by_key(|c| c.number);
    found.unreadable.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

pub(super) fn count(dir: &Path) -> Result<usize, Error> {
    Ok(entries(dir)?.iter().filter(|n| is_change_name(n)).count())
}

fn highest(dir: &Path) -> Result<u64, Error> {
    let numbers = entries(dir)?;
    Ok(numbers.iter().filter_map(|n| n.to_str()).filter_map(|n| number_of(n, ".taken").or_else(|| number_of(n, ".json"))).max().unwrap_or(0))
}

/// A number that no program was given before (EXT-591). `<n>.taken` is made new, so only one
/// program gets `n`. The highest of these files is never removed; a program that took a number whose
/// file was tidied away meanwhile sees a higher one and takes another.
pub(super) fn claim(dir: &Path) -> Result<u64, Error> {
    for _ in 0..100 {
        let number = highest(dir)?.checked_add(1).ok_or(Error::NoFreeNumber)?;
        match fsutil::create_new_private(&dir.join(format!("{number}.taken")), b"") {
            Ok(()) if highest(dir)? == number => return Ok(number),
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io_error(e)),
        }
    }
    Err(Error::NoFreeNumber)
}

/// Remove the empty number files far below `number`, which the caller was given.
pub(super) fn tidy_claims(dir: &Path, number: u64) {
    let Ok(names) = entries(dir) else { return };
    for name in names {
        if name.to_str().and_then(|n| number_of(n, ".taken")).is_some_and(|n| n < number.saturating_sub(KEPT_CLAIMS)) {
            // one that stays does no harm
            let _ = std::fs::remove_file(dir.join(name));
        }
    }
}

/// Move `path` of the account folders `parts` to the trash folder, under a name that is free.
pub(super) fn to_trash(root: &Path, parts: &[String; 2], path: &Path) -> Result<PathBuf, Error> {
    let dir = made_folder(root, &[TRASH, &parts[0], &parts[1]])?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name = cut(&name, 150).0;
    for k in 0..10_000 {
        let to = dir.join(format!("{k}-{name}"));
        match fsutil::rename_noreplace(path, &to) {
            Ok(()) => {
                fsutil::sync_folder(&dir);
                if let Some(from) = path.parent() {
                    fsutil::sync_folder(from);
                }
                return Ok(to);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io_error(e)),
        }
    }
    Err(Error::NoFreeNumber)
}
