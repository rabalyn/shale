//! The search for the unlinked mentions of a note (LINK-007): the name of the note, or an alias, in the plain text of another
//! note. It is taken out of the vault as a [`MentionSearch`], which holds what it reads and can run on a thread (PERF-088).
//!
//! What a mention is: a line whose [`name_key`] holds the `name_key` of a name. Normalising every line of every note costs
//! most of the time, so a note, and then a line, is first asked whether it can hold a name at all (PERF-087). That question is
//! answered from the bytes and never says no to a line that holds one:
//!
//! - `name_key` is NFC and then lower case. An ASCII character of its result comes from the same ASCII letter in any case, or
//!   from one of the four characters of [`alias`]; no other character turns into ASCII.
//! - NFC and lower case put nothing between, and take nothing from between, two ASCII characters that are next to each other in
//!   the result: what disappears was composed into the character before it, which is then no longer ASCII.
//! - So a line that holds a name holds its longest run of ASCII characters, byte for byte apart from case and those four.
//!
//! A name without such a run (Cyrillic, Greek, CJK) has no bytes to look for: a note without any character outside ASCII
//! cannot hold it, and every other note is normalised once as a whole, which gives the same result as line by line because
//! nothing composes across a line break.

use super::{name_key, sort_key, NoteIndex, Vault};
use crate::markdown;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The shortest run of ASCII characters of a name that is worth looking for.
const RUN: usize = 2;

#[cfg(test)]
thread_local! {
    /// how many notes the search looked at on this thread (tests, PERF-087)
    pub(crate) static MENTION_NOTES_LOOKED_AT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// how many lines it normalised (tests, PERF-087)
    pub(crate) static MENTION_LINES_NORMALISED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A name that is looked for.
struct Name {
    /// its `name_key`
    key: String,
    /// its longest run of ASCII characters, of [`RUN`] or more
    run: Option<String>,
}

impl Name {
    fn new(key: String) -> Self {
        let run = key.split(|c: char| !c.is_ascii()).max_by_key(|s| s.len()).filter(|s| s.len() >= RUN).map(str::to_string);
        Name { key, run }
    }

    fn may_be_in_note(&self, text: &str) -> bool {
        match &self.run {
            Some(run) => holds(text.as_bytes(), run.as_bytes()),
            None => !text.is_ascii() && name_key(text).contains(self.key.as_str()),
        }
    }

    fn may_be_in_line(&self, line: &str) -> bool {
        match &self.run {
            Some(run) => holds(line.as_bytes(), run.as_bytes()),
            None => !line.is_ascii(),
        }
    }
}

/// The one character outside ASCII that NFC or lower case turns into the ASCII character `a`: the Kelvin sign, the capital I
/// with a dot (lower case `i` and a combining dot), the Greek question mark and the Greek varia.
fn alias(a: u8) -> Option<&'static str> {
    match a {
        b'k' => Some("\u{212A}"),
        b'i' => Some("\u{130}"),
        b';' => Some("\u{37E}"),
        b'`' => Some("\u{1FEF}"),
        _ => None,
    }
}

/// Whether `text` starts with `run` (lower case), in any case.
fn starts_with_run(mut text: &[u8], run: &[u8]) -> bool {
    for &a in run {
        text = match text.split_first() {
            Some((b, rest)) if b.eq_ignore_ascii_case(&a) => rest,
            _ => match alias(a).and_then(|c| text.strip_prefix(c.as_bytes())) {
                Some(rest) => rest,
                None => return false,
            },
        };
    }
    true
}

/// Whether `run` is somewhere in `text`: one pass, nothing allocated.
fn holds(text: &[u8], run: &[u8]) -> bool {
    (0..text.len()).any(|i| starts_with_run(&text[i..], run))
}

/// A search for the mentions of one note: the names and the notes as they were when it was made. The notes are shared with
/// the vault, not copied.
pub struct MentionSearch {
    names: Vec<Name>,
    notes: Vec<(PathBuf, Arc<NoteIndex>)>,
}

impl MentionSearch {
    /// The notes that mention a name outside a link: (source, [(line number, line text)]), by path. `cancel` ends the search
    /// before the next note; what it found by then is not a result.
    pub fn run(&self, cancel: &AtomicBool) -> Vec<(PathBuf, Vec<(usize, String)>)> {
        let mut out = Vec::new();
        for (src, n) in &self.notes {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            #[cfg(test)]
            MENTION_NOTES_LOOKED_AT.with(|c| c.set(c.get() + 1));
            if !self.names.iter().any(|name| name.may_be_in_note(&n.text)) {
                continue;
            }
            let lines = self.lines_of(n);
            if !lines.is_empty() {
                out.push((src.clone(), lines));
            }
        }
        out.sort_by_cached_key(|(p, _)| sort_key(p));
        out
    }

    fn lines_of(&self, n: &NoteIndex) -> Vec<(usize, String)> {
        let link_ranges: Vec<_> = n.links.iter().map(|l| l.range.clone()).collect();
        let mut lines = Vec::new();
        for (li, (off, line)) in markdown::lines_with_offsets(&n.text).into_iter().enumerate() {
            if !self.names.iter().any(|name| name.may_be_in_line(line)) {
                continue;
            }
            #[cfg(test)]
            MENTION_LINES_NORMALISED.with(|c| c.set(c.get() + 1));
            let lower = name_key(line);
            let hit = if lower.len() != line.len() {
                // non-ASCII case folding or normalisation changed lengths; fall back to a simple contains check
                self.names.iter().any(|name| lower.contains(name.key.as_str())) && !n.links.iter().any(|l| l.range.start >= off && l.range.end <= off + line.len())
            } else {
                self.names.iter().any(|name| {
                    let mut start = 0;
                    while let Some(p) = lower[start..].find(name.key.as_str()) {
                        let abs = off + start + p;
                        if !link_ranges.iter().any(|r| r.contains(&abs)) {
                            return true;
                        }
                        start += p + name.key.len();
                    }
                    false
                })
            };
            if hit {
                lines.push((li, line.trim().to_string()));
            }
        }
        lines
    }
}

impl Vault {
    /// The search for the unlinked mentions of the note `rel`; none when it has no name of three letters or more. Making it
    /// reads no text.
    pub fn mention_search(&self, rel: &Path) -> Option<MentionSearch> {
        let f = self.file(rel)?;
        let names: Vec<Name> = std::iter::once(f.display_name()).chain(self.aliases_of(rel).iter().cloned()).map(|n| name_key(&n)).filter(|n| n.len() >= 3).map(Name::new).collect();
        if names.is_empty() {
            return None;
        }
        let notes = self.notes.iter().filter(|(src, _)| src.as_path() != rel && !self.is_shadow_copy(src)).map(|(src, n)| (src.clone(), n.clone())).collect();
        Some(MentionSearch { names, notes })
    }

    /// [`Vault::mention_search`] run here, for tests and benchmarks: the window runs it on a thread (PERF-088).
    #[cfg(any(test, feature = "bench"))]
    pub fn unlinked_mentions(&self, rel: &Path) -> Vec<(PathBuf, Vec<(usize, String)>)> {
        self.mention_search(rel).map(|s| s.run(&AtomicBool::new(false))).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
