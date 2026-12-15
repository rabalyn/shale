//! The open links of the move (ADDON-042, #1401): the notes whose links to a moved note or file could not be rewritten, kept for the next start and
//! for Move now. A small list in the vault's device-local state ([`crate::device_local::local_dir`], never in the vault and never synced), beside
//! the list of files that could not be moved ([`super::retry`]) and in its style: one line each, tab separated, written whole and synced before
//! the journal of the move is removed (so the journal stays while the list cannot be written).
//!
//! ```text
//! <note> <old path> <new path> <the note's path before it moved> <cross|plain> <the reason>
//! ```
//!
//! The note is where the note is now. `cross` marks a file that crossed a mount: its original stays until no link names it. The list does **not**
//! block the sources or the sync (a read-only note must not block a vault for good); every start and Move now tries the entries again
//! ([`super::run`]), after the device's recorded yes (ADDON-041). A line that does not parse, or names a path outside the vault, makes the list
//! damaged: it is kept as `.broken-<date>` and said; a list that cannot be read stops the run and is never overwritten.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// The file in the device-local folder.
pub const FILE: &str = "addons-move.links";

/// One note with links that still name the old place of something that moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    /// The note, where it is now (vault-relative).
    pub note: PathBuf,
    /// The path its links name: where the moved note or file was.
    pub old: PathBuf,
    /// Where it is now.
    pub new: PathBuf,
    /// The note's own path before the move (a link written relative to its old folder is read from there); the note itself when it did not move.
    pub was: PathBuf,
    /// `new` is the checked copy of a file that crossed a mount: the original `old` goes when no link names it.
    pub cross: bool,
    /// Why the links could not be rewritten the last time.
    pub why: String,
}

/// The list as it is on disk, read without changing anything (the question before the first move, ADDON-041).
#[derive(Debug, Default)]
pub struct Peek {
    /// The lines that could be read.
    pub entries: Vec<Open>,
    /// Some line could not be read, or the file is not text.
    pub damaged: bool,
    /// The file is there and cannot be read: why.
    pub unreadable: Option<String>,
}

/// The list a run starts from.
#[derive(Debug, Default)]
pub struct Loaded {
    pub entries: Vec<Open>,
    /// A damaged list was set aside as this file; the lines that could be read are in `entries`.
    pub broken: Option<PathBuf>,
}

fn path(root: &Path) -> PathBuf {
    crate::device_local::local_dir(root).join(FILE)
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r")
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// A vault-relative path made of names only: nothing absolute, no `..`, not empty.
fn inside(p: &Path) -> bool {
    !p.as_os_str().is_empty() && p.components().all(|c| matches!(c, Component::Normal(_)))
}

fn parse_line(line: &str) -> Option<Open> {
    let mut f = line.split('\t');
    let (note, old, new, was, kind, why) = (f.next()?, f.next()?, f.next()?, f.next()?, f.next()?, f.next()?);
    if f.next().is_some() {
        return None;
    }
    let cross = match kind {
        "cross" => true,
        "plain" => false,
        _ => return None,
    };
    let path = |s: &str| PathBuf::from(unescape(s));
    let open = Open { note: path(note), old: path(old), new: path(new), was: path(was), cross, why: unescape(why) };
    [&open.note, &open.old, &open.new, &open.was].iter().all(|p| inside(p)).then_some(open)
}

/// The entries of `text` and whether a line could not be read.
fn parse(text: &str) -> (Vec<Open>, bool) {
    let mut entries = Vec::new();
    let mut damaged = false;
    for line in text.lines().filter(|l| !l.is_empty()) {
        match parse_line(line) {
            Some(e) => entries.push(e),
            None => damaged = true,
        }
    }
    (entries, damaged)
}

/// Read the list and change nothing.
pub fn peek(root: &Path) -> Peek {
    match crate::fsutil::read(path(root)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Peek::default(),
        Err(e) => Peek { unreadable: Some(e.to_string()), ..Peek::default() },
        Ok(bytes) => match String::from_utf8(bytes) {
            Err(_) => Peek { damaged: true, ..Peek::default() },
            Ok(text) => {
                let (entries, damaged) = parse(&text);
                Peek { entries, damaged, unreadable: None }
            }
        },
    }
}

/// Read the list for a run. A list that cannot be read is an error that stops the run and leaves the file as it is; a damaged one is set aside as
/// `<file>.broken-<date>` (`vault_state::broken_name`) and the run goes on with the lines that could be read; when it cannot be set aside the run stops.
pub fn load(root: &Path) -> Result<Loaded, String> {
    let seen = peek(root);
    if let Some(why) = seen.unreadable {
        return Err(format!("The list of open links of the move cannot be read ({why}): it is kept as it is and nothing is moved."));
    }
    if !seen.damaged {
        return Ok(Loaded { entries: seen.entries, broken: None });
    }
    let file = path(root);
    let stopped = |why: String| format!("The list of open links of the move is damaged and could not be set aside ({why}): it is kept as it is and nothing is moved.");
    crate::device_local::write_path(root, &file).map_err(|e| stopped(e.to_string()))?;
    let kept = crate::vault_state::broken_name(&file);
    crate::fsutil::rename_noreplace(&file, &kept).map_err(|e| stopped(e.to_string()))?;
    // the lines that could be read go back at once: a stop before the end of the run must not lose them
    if !seen.entries.is_empty() {
        write(root, &seen.entries).map_err(|e| format!("The list of open links of the move was damaged and is kept as {}, but the entries that could be read could not be written back ({e}): nothing is moved.", kept.display()))?;
    }
    Ok(Loaded { entries: seen.entries, broken: Some(kept) })
}

/// Keep `list` for the next run, written whole and synced; an empty list takes the file away.
pub fn write(root: &Path, list: &[Open]) -> io::Result<()> {
    let file = path(root);
    if list.is_empty() {
        return match fs::remove_file(&file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let rel = crate::vault::rel_to_string;
    let text: String = list.iter().map(|o| format!("{}\t{}\t{}\t{}\t{}\t{}\n", escape(&rel(&o.note)), escape(&rel(&o.old)), escape(&rel(&o.new)), escape(&rel(&o.was)), if o.cross { "cross" } else { "plain" }, escape(&o.why))).collect();
    if let Some(dir) = file.parent() {
        crate::device_local::write_path(root, dir)?;
        fs::create_dir_all(dir)?;
    }
    crate::device_local::write_path(root, &file)?;
    crate::fsutil::write_atomic(&file, text.as_bytes())
}

/// Add `entry` to `list`; one for the same note and the same pair is kept once, with the newer reason.
pub fn add(list: &mut Vec<Open>, entry: Open) {
    match list.iter_mut().find(|o| o.note == entry.note && o.old == entry.old && o.new == entry.new) {
        Some(found) => {
            found.why = entry.why;
            found.cross |= entry.cross;
        }
        None => list.push(entry),
    }
}
