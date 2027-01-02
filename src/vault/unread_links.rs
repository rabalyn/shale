//! What a note that cannot be read may link (ADDON-036, SYNC-141, #1542, #1823). The index has no links of such a note and its type is not known, so
//! its links are looked for in the bytes of its file: when in doubt, the note is taken to link the file. Nothing here knows of publishing or of git;
//! each caller says in its own words what follows from it.

use super::{guarded, name_key, FileKind, Vault};
use crate::markdown;
use std::collections::{BTreeSet, HashSet};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[cfg(test)]
thread_local! {
    /// How many note files were read on this thread to look for what they may link.
    pub(crate) static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The work of [`names_held`] on this thread: positions of a text looked at plus narrowings of the range of names.
    static STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A note whose file cannot be read at all, so nothing is known of what it links.
#[derive(Debug)]
pub(crate) struct Unreadable {
    /// Vault-relative.
    pub(crate) note: PathBuf,
    pub(crate) error: io::Error,
}

/// What the bytes of one such note say it may link.
pub(crate) struct UnreadNote {
    /// The keys (`name_key`) of each text the bytes may be, as it is and percent-decoded.
    held: Vec<String>,
    /// The targets of the links found in these texts, as written.
    targets: Vec<String>,
}

impl UnreadNote {
    /// Reads the note file `abs`. `None`: it is gone, so it links nothing. An error: nothing is known of its links; with a `limit`, also for a file
    /// of more bytes than that.
    pub(crate) fn read(abs: &Path, limit: Option<u64>) -> io::Result<Option<UnreadNote>> {
        #[cfg(test)]
        READS.set(READS.get() + 1);
        let bytes = match limit {
            Some(limit) => read_up_to(abs, limit),
            None => crate::fsutil::read(abs),
        };
        match bytes {
            Ok(bytes) => Ok(Some(UnreadNote::of(&bytes))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn of(bytes: &[u8]) -> UnreadNote {
        let texts = readings(bytes);
        let mut held: Vec<String> = texts.iter().flat_map(|t| [name_key(t), name_key(&markdown::percent_decode(t))]).collect();
        held.dedup();
        // (the parser may fail on this very text: then only the names count)
        let mut targets: Vec<String> = texts.iter().filter_map(|t| guarded(t, || markdown::find_links(t)).ok()).flatten().map(|l| l.target).collect();
        targets.sort();
        targets.dedup();
        UnreadNote { held, targets }
    }

    /// Which of the file names with these keys ([`file_key`]) the note may link. The file need not be in the vault any more: its name is in the bytes,
    /// or a link names it, also one with damaged characters.
    pub(crate) fn may_link<'n>(&self, names: &[&'n str]) -> HashSet<&'n str> {
        let mut found = names_held(&self.held, names);
        let targets = self.targets.iter().map(|t| name_key(&markdown::percent_decode(last_part(t))));
        let (damaged, exact): (HashSet<String>, HashSet<String>) = targets.partition(|t| t.contains('\u{fffd}'));
        let linked = |name: &&str| !name.is_empty() && (exact.contains(*name) || damaged.iter().any(|d| fits(name, d)));
        found.extend(names.iter().copied().filter(linked));
        found
    }
}

/// The key a file is looked for by: `name_key` of its file name.
pub(crate) fn file_key(rel: &Path) -> String {
    name_key(&rel.file_name().unwrap_or_default().to_string_lossy())
}

/// Which of `names` one of `texts` holds; an empty name is held by none. Each text is gone through **once for all names**, so the work grows with the
/// length of the texts and of the longest name, hardly with the number of names.
fn names_held<'n>(texts: &[String], names: &[&'n str]) -> HashSet<&'n str> {
    let mut sorted: Vec<&'n str> = names.iter().copied().filter(|n| !n.is_empty()).collect();
    sorted.sort_unstable();
    sorted.dedup();
    let mut first = [false; 256];
    for name in &sorted {
        first[usize::from(name.as_bytes()[0])] = true;
    }
    let mut found = vec![false; sorted.len()];
    for text in texts {
        let bytes = text.as_bytes();
        for (at, byte) in bytes.iter().enumerate() {
            step();
            if first[usize::from(*byte)] {
                find_at(&bytes[at..], &sorted, &mut found);
            }
        }
    }
    sorted.into_iter().zip(found).filter_map(|(name, hit)| hit.then_some(name)).collect()
}

/// Marks the names (sorted, without doubles) that `text` begins with: the range of those that agree with it is narrowed byte by byte until it is empty.
fn find_at(text: &[u8], sorted: &[&str], found: &mut [bool]) {
    let (mut lo, mut hi) = (0, sorted.len());
    for (depth, byte) in text.iter().enumerate() {
        step();
        // (a name that ends here sorts before every longer one of the range and drops out)
        let at = |name: &&str| name.as_bytes().get(depth).copied();
        lo += sorted[lo..hi].partition_point(|name| at(name) < Some(*byte));
        hi = lo + sorted[lo..hi].partition_point(|name| at(name) == Some(*byte));
        if lo == hi {
            return;
        }
        // (the one name that may end after this byte is the first of the range)
        if sorted[lo].len() == depth + 1 {
            found[lo] = true;
        }
    }
}

fn step() {
    #[cfg(test)]
    STEPS.set(STEPS.get() + 1);
}

fn read_up_to(abs: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    crate::fsutil::open_read(abs)?.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "it is too large to be looked into"));
    }
    Ok(bytes)
}

fn last_part(target: &str) -> &str {
    target.rsplit('/').next().unwrap_or(target)
}

/// A file that is no note, with the keys (`name_key`) of its file name and of the name links use.
struct Linkable<'a> {
    rel: &'a Path,
    name: String,
    link_name: String,
}

/// Adds to `linked` the files of the vault that a note which cannot be read may link: those whose file name its bytes may hold, and those that a
/// link found in its text resolves to. Nothing is read when every note can be read. A note that is gone meanwhile links nothing; one whose file
/// cannot be read at all is an error, because nothing is known of its files.
pub(crate) fn add_may_link(vault: &Vault, linked: &mut BTreeSet<PathBuf>) -> Result<(), Unreadable> {
    let mut unread: Vec<&Path> = vault.notes.iter().filter(|(rel, n)| n.unreadable.is_some() && !vault.is_shadow_copy(rel)).map(|(rel, _)| rel.as_path()).collect();
    if unread.is_empty() {
        return Ok(());
    }
    unread.sort();
    let files: Vec<Linkable> = vault.files.iter().filter(|f| f.kind != FileKind::Note).map(|f| Linkable { rel: &f.rel, name: name_key(&f.rel.file_name().unwrap_or_default().to_string_lossy()), link_name: name_key(&f.link_name) }).collect();
    let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
    for rel in unread {
        let read = UnreadNote::read(&vault.abs(rel), None).map_err(|error| Unreadable { note: rel.to_path_buf(), error })?;
        let Some(note) = read else { continue };
        let held = names_held(&note.held, &names);
        linked.extend(files.iter().filter(|f| held.contains(f.name.as_str())).map(|f| f.rel.to_path_buf()));
        add_targets(vault, rel, &files, &note.targets, linked);
    }
    Ok(())
}

/// The files that the link targets of the note `rel` resolve to; a target that holds a replacement character takes every file that fits it.
fn add_targets(vault: &Vault, rel: &Path, files: &[Linkable], targets: &[String], linked: &mut BTreeSet<PathBuf>) {
    for target in targets {
        linked.extend(vault.resolve(target, Some(rel)).filter(|found| found != rel));
    }
    let damaged: HashSet<String> = targets.iter().filter(|t| t.contains('\u{fffd}')).map(|t| name_key(last_part(t))).collect();
    let fitting = files.iter().filter(|f| damaged.iter().any(|d| fits(&f.name, d) || fits(&f.link_name, d)));
    linked.extend(fitting.map(|f| f.rel.to_path_buf()));
}

/// The texts the bytes may be: UTF-8, and UTF-16 in either byte order, each with a replacement character for what is none.
fn readings(bytes: &[u8]) -> [String; 3] {
    let wide = |unit: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes.as_chunks::<2>().0.iter().map(|p| unit(*p)).collect::<Vec<_>>());
    [String::from_utf8_lossy(bytes).into_owned(), wide(u16::from_le_bytes), wide(u16::from_be_bytes)]
}

/// Whether `name` fits `damaged`, a link target in which each replacement character stands for any characters.
fn fits(name: &str, damaged: &str) -> bool {
    let mut parts = damaged.split('\u{fffd}').peekable();
    let Some(mut rest) = parts.next().and_then(|first| name.strip_prefix(first)) else { return false };
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return rest.ends_with(part);
        }
        let Some(at) = rest.find(part) else { return false };
        rest = &rest[at + part.len()..];
    }
    rest.is_empty()
}

#[cfg(test)]
#[path = "unread_links_tests.rs"]
mod tests;
