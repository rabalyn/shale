//! Bringing pasted files and pictures into the vault (MEDIA-033): what is refused, and the copy that runs in a background job. All writing goes
//! through [`intake::bring`](super::intake::bring) and [`save_bytes`](super::save_bytes), under the lock on the vault's files.

use super::intake::{self, Choice, Taken};
use super::outside::Library;
use crate::busy::Cancel;
use eframe::egui::ColorImage;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// More files than this are not copied by one paste.
pub const MAX_FILES: usize = 50;

/// What was pasted.
#[derive(Clone, Debug)]
pub enum Item {
    Files(Vec<PathBuf>),
    Picture(Arc<ColorImage>),
}

/// Where the links go when the copy is done.
#[derive(Clone, Debug)]
pub enum To {
    /// `text` is the note as it was at the paste and `at` the place (bytes) in it: the cursor, or the selection that the paste replaces
    Note {
        rel: PathBuf,
        text: String,
        at: Range<usize>,
        line: bool,
    },
    Mail {
        draft: String,
    },
    /// the box of a room (no other chat box takes files)
    Chat {
        account: String,
        room: String,
    },
    /// the post written in this tab
    Social {
        tab: u64,
        account: String,
    },
}

#[derive(Clone, Debug)]
pub struct Request {
    pub item: Item,
    pub to: To,
}

/// A pasted text that names files (EDIT-019): the person is asked whether the files are copied or linked, or the text pasted. `to` is where the
/// links go, `text` the paste of the text itself.
#[derive(Clone, Debug)]
pub struct Question {
    pub files: Vec<PathBuf>,
    pub to: To,
    pub text: Insert,
}

/// One file that is in the vault now (`rel`), or linked where it is (`rel` None).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Put {
    pub rel: Option<PathBuf>,
    pub link: String,
}

/// What one paste did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub put: Vec<Put>,
    /// files newly written into the vault
    pub copied: usize,
    pub linked: usize,
    /// refused or failed, each with its name and why
    pub failed: Vec<String>,
    /// Cancel or a lock that could not be had ended it before the last file
    pub stopped: bool,
}

impl Done {
    /// The message of the toast.
    pub fn message(&self) -> String {
        let mut parts = vec![];
        match self.copied {
            0 => {}
            1 => parts.push("Saved 1 file to the media folder".to_string()),
            n => parts.push(format!("Saved {n} files to the media folder")),
        }
        match self.linked {
            0 => {}
            1 => parts.push("Linked 1 file where it is".to_string()),
            n => parts.push(format!("Linked {n} files where they are")),
        }
        if self.put.len() > self.copied + self.linked {
            parts.push("Some files were in the vault already".into());
        }
        if !self.failed.is_empty() {
            parts.push(format!("could not copy {}", self.failed.join(", ")));
        }
        if self.stopped {
            parts.push("stopped before the last file".into());
        }
        parts.join("; ")
    }
}

/// Why `path` is not copied: it must be an ordinary file with an absolute path on this computer. Only looks at the file, never reads it.
pub fn refusal(path: &Path) -> Option<&'static str> {
    let text = path.to_string_lossy();
    if text.starts_with("\\\\") || text.starts_with("//") {
        return Some("it is on the network or a device");
    }
    if !path.is_absolute() {
        return Some("it has no full path on this computer");
    }
    match std::fs::symlink_metadata(path) {
        Err(_) => Some("it cannot be read"),
        Ok(m) if m.file_type().is_symlink() => Some("it is a symbolic link"),
        Ok(m) if m.is_dir() => Some("it is a folder"),
        Ok(m) if !m.is_file() => Some("it is not an ordinary file"),
        Ok(_) => None,
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

/// Whether two small files hold the same bytes.
fn same_small(a: &Path, b: &Path) -> bool {
    let hash = super::dedup::hash_file;
    matches!((hash(a), hash(b)), (Ok(x), Ok(y)) if x == y)
}

/// The file of `small` (vault-relative paths below the media folder) that is a copy of `src` by its name and bytes. The index of equal files
/// (IMP-101) does not list files under [`super::dedup::MIN_SIZE`].
fn small_copy(root: &Path, small: &[PathBuf], src: &Path) -> Option<PathBuf> {
    let len = std::fs::metadata(src).ok()?.len();
    if len >= super::dedup::MIN_SIZE {
        return None;
    }
    let suffix = format!("_{}", name_of(src));
    small.iter().find(|rel| name_of(rel).ends_with(&suffix) && std::fs::metadata(root.join(rel)).is_ok_and(|m| m.len() == len) && same_small(src, &root.join(rel))).cloned()
}

/// Copy (or link, for `how` = Link) what was pasted. `small` are the files of the media folder, for [`small_copy`]. Runs in a job.
pub fn bring_in(root: &Path, libraries: &[Library], item: &Item, how: Choice, date: (i32, u32, u32), small: &[PathBuf], cancel: &Cancel) -> Done {
    let mut done = Done::default();
    let tree = crate::git::TreeLock::for_vault(root);
    match item {
        Item::Picture(img) => {
            let saved = super::png_bytes(img).and_then(|png| {
                let held = tree.hold_in_steps(&cancel.flag()).ok_or_else(|| crate::i18n::tr("paste-tree-busy"))?;
                super::save_bytes(&held, root, "Pasted image.png", &png, date).map_err(|e| e.to_string())
            });
            match saved {
                Ok(rel) => {
                    done.copied = 1;
                    done.put.push(Put { link: super::link_for(&rel), rel: Some(rel) });
                }
                Err(e) => done.failed.push(format!("the pasted picture: {e}")),
            }
        }
        Item::Files(files) if files.len() > MAX_FILES => done.failed.push(format!("{} files: at most {MAX_FILES} can be pasted at once", files.len())),
        Item::Files(files) => {
            let mut small = small.to_vec();
            for file in files {
                if cancel.is_cancelled() {
                    done.stopped = true;
                    break;
                }
                if let Some(why) = refusal(file) {
                    done.failed.push(format!("“{}”: {why}", name_of(file)));
                    continue;
                }
                let held = if intake::copies(how, file) {
                    let Some(held) = tree.hold_in_steps(&cancel.flag()) else {
                        done.stopped = true;
                        break;
                    };
                    Some(held)
                } else {
                    None
                };
                if let Some(rel) = held.as_ref().and_then(|_| small_copy(root, &small, file)) {
                    done.put.push(Put { link: super::link_for(&rel), rel: Some(rel) });
                    continue;
                }
                match intake::bring_deduped(held.as_ref(), root, libraries, file, how, date, &super::dedup::Reuse::Read) {
                    Ok(taken) => {
                        let link = taken.link();
                        let rel = match taken {
                            Taken::Copied(rel) => {
                                done.copied += 1;
                                small.push(rel.clone());
                                Some(rel)
                            }
                            Taken::InVault(rel) | Taken::Reused { rel, .. } => Some(rel),
                            Taken::Linked { .. } => {
                                done.linked += 1;
                                None
                            }
                        };
                        done.put.push(Put { rel, link });
                    }
                    Err(e) => done.failed.push(format!("“{}”: {e}", name_of(file))),
                }
            }
        }
    }
    done
}

/// How many bytes the front matter at the top of `text` takes.
pub fn front_len(text: &str) -> usize {
    text.split_inclusive('\n').take(crate::markdown::front_matter_lines(text)).map(str::len).sum()
}

/// Where the links go in `now`, when the paste was made at `at` in `before`: the same place in a text that was only changed before or behind it;
/// None when the text around it changed. A save stamps the properties at any time, so a place behind them is looked for in the bodies alone
/// (EDIT-506).
pub fn place(before: &str, now: &str, at: Range<usize>) -> Option<Range<usize>> {
    let (old, new) = (front_len(before), front_len(now));
    if at.start < old {
        return in_text(before, now, at);
    }
    let found = in_text(&before[old..], &now[new..], at.start - old..at.end - old)?;
    Some(found.start + new..found.end + new)
}

/// The place of what a dialog inserts or replaces (EDIT-506): sure or none. `at` of `before` is found in the body of `now` when the bodies are
/// equal, or when what lies around it allows one place only under every reading of the change: it stays where it was (wholly in the common start,
/// in front of what the common end can take of it) or moved with the end (the other way round). Two different places are none, and so is a place
/// in one of two equal texts of which one was added or deleted. The bytes at the place found are those of `at`. A place in the properties is
/// none.
pub fn place_sure(before: &str, now: &str, at: Range<usize>) -> Option<Range<usize>> {
    let (old, new) = (front_len(before), front_len(now));
    if at.start < old {
        return None;
    }
    let (a, b) = (&before[old..], &now[new..]);
    let r = at.start - old..at.end - old;
    let found = if a == b {
        r
    } else {
        // where the common start and end overlap, it cannot be told which of the equal texts changed: neither bound reaches into the other
        let (cs, ce, m) = (common_start(a, b), common_end(a, b, 0), a.len().min(b.len()));
        let kept = (r.end <= cs.min(m - ce)).then(|| r.clone());
        let moved = (r.start >= a.len() - ce.min(m - cs)).then(|| r.start + b.len() - a.len()..r.end + b.len() - a.len());
        match (kept, moved) {
            (Some(k), Some(m)) if k != m => return None,
            (k, m) => k.or(m)?,
        }
    };
    Some(found.start + new..found.end + new)
}

/// The bytes that both texts start with, up to a character boundary.
fn common_start(before: &str, now: &str) -> usize {
    let mut n = before.bytes().zip(now.bytes()).take_while(|(x, y)| x == y).count();
    while !before.is_char_boundary(n) || !now.is_char_boundary(n) {
        n -= 1;
    }
    n
}

/// The bytes that both texts end with behind their first `skip` bytes, from a character boundary on.
fn common_end(before: &str, now: &str, skip: usize) -> usize {
    let (a, b) = (&before.as_bytes()[skip..], &now.as_bytes()[skip..]);
    let mut n = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    while !before.is_char_boundary(before.len() - n) || !now.is_char_boundary(now.len() - n) {
        n -= 1;
    }
    n
}

fn in_text(before: &str, now: &str, at: Range<usize>) -> Option<Range<usize>> {
    if before == now {
        return Some(at);
    }
    let start = common_start(before, now);
    if at.end <= start {
        return Some(at);
    }
    let end = common_end(before, now, start);
    (at.start >= before.len() - end).then(|| at.start + now.len() - before.len()..at.end + now.len() - before.len())
}

/// A note's part of a paste: what it was at the paste and the links to put there.
#[derive(Clone, Debug)]
pub struct Insert {
    pub before: String,
    pub at: Range<usize>,
    /// vim's `p`: on a line of its own below the cursor's line
    pub line: bool,
    pub links: Vec<String>,
}

/// Where the links of an [`Insert`] go in the text as it is now.
#[derive(Debug, PartialEq, Eq)]
pub struct Placed {
    pub at: Range<usize>,
    pub text: String,
    /// the text around the place of the paste changed: the links are not where they were pasted
    pub elsewhere: bool,
}

/// What a person is told when [`Placed::elsewhere`].
pub const MOVED: &str = "The note changed where you pasted, so the link was put at the cursor";

impl Insert {
    /// `cursor`: the byte of `now` that the links go to when the place of the paste is gone.
    pub fn place(&self, now: &str, cursor: usize) -> Placed {
        let found = place(&self.before, now, self.at.clone());
        let elsewhere = found.is_none();
        let at = found.unwrap_or(cursor..cursor);
        if self.line {
            let end = now[at.start..].find('\n').map_or(now.len(), |i| at.start + i);
            let text = format!("\n{}", self.links.join("\n"));
            return Placed { at: end..end, text, elsewhere };
        }
        // in a table row the links stay in their one cell, their bar escaped (LINK-085); (vim's line below the cursor is no row)
        let text = if crate::markdown::in_table_row(now, at.start) { crate::markdown::escape_bars(&self.links.join(" ")) } else { self.links.join("\n") };
        Placed { at, text, elsewhere }
    }
}

#[cfg(test)]
#[path = "paste_in_tests.rs"]
mod tests;
