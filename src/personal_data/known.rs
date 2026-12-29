//! The names and addresses of the vault's own known contacts (SITE-100): the address books (also the
//! Zammad contacts), and every note that says `type: person` or `type: contact`. Their full names and
//! street addresses are looked for in what would be published or pushed. Plain word matching on this
//! computer: the text is cut into words once, and every run of words is looked up in a set, so the
//! time grows with the text and not with the number of contacts (DEV-061).
//!
//! Only a name of two words or more counts (a first name alone is in every other note), and a street
//! address needs a number. E-mail addresses and phone numbers of a contact are found by the general rules.

use super::detect::Hit;
use super::{below, nfc, Kind};
use crate::limits::MAX_PERSONAL_KNOWN_PHRASES;
use crate::markdown;
use crate::vault::{rel_to_string, title_of, NoteIndex, Vault};
use crate::vault_state::VaultSettings;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

/// The most words of one phrase that are looked for.
const MAX_WORDS: usize = 6;

/// Keys of a contact note's front matter that hold a name.
const NAME_KEYS: [&str; 6] = ["name", "fullname", "full-name", "full_name", "display-name", "aliases"];

/// Keys of a contact note's front matter that hold a postal address.
const ADDRESS_KEYS: [&str; 7] = ["address", "street", "adr", "home-address", "work-address", "postal-address", "location"];

/// The known contacts: phrases (words in lower case, one space between) of names and street addresses.
#[derive(Clone, Debug, Default)]
pub struct Known {
    phrases: HashSet<String>,
    /// the numbers of words that a phrase has, longest first
    lengths: Vec<usize>,
    /// more phrases than [`MAX_PERSONAL_KNOWN_PHRASES`] were there: the rest is not looked for
    pub truncated: bool,
    /// The notes in an address book folder that cannot be read (damaged text, or its reading failed, DATA-034), as paths in the vault, sorted: their
    /// text counted as empty, so only their file name gave names, and the names and addresses in them were not looked for (SITE-100). Only [`KnownSource::read`]
    /// fills it. A note that cannot be read **outside** the address book folders is not here: its type cannot be known, so nobody can say it is a contact
    /// (the same line as SYNC-141 draws for the links of an unreadable note).
    pub unread: Vec<String>,
    /// What the unreadable notes are, as a number: the paths and the file stamp of each, so that it changes when the set or one of the files changes (SITE-093).
    pub unread_stamp: u64,
    /// what the set is, as a hash: a stored result is only good for the set it was made with
    print: String,
}

/// The words of `text` in lower case with where they lie (byte positions).
fn words(text: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        match (c.is_alphanumeric(), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                out.push((s, i, text[s..i].to_lowercase()));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, text.len(), text[s..].to_lowercase()));
    }
    out
}

/// The phrases a name stands for: all of it, first and last word, and last and first word (so
/// `Müller, Hans` and `Hans Müller` are one person).
fn name_phrases(name: &str) -> Vec<String> {
    if name.contains('@') {
        return Vec::new();
    }
    let name = nfc(name);
    let w: Vec<String> = words(&name).into_iter().map(|(_, _, w)| w).collect();
    if w.len() < 2 {
        return Vec::new();
    }
    let mut out = Vec::new();
    if w.len() <= MAX_WORDS {
        out.push(w.join(" "));
    }
    let (first, last) = (&w[0], &w[w.len() - 1]);
    out.push(format!("{first} {last}"));
    out.push(format!("{last} {first}"));
    out.retain(|p| p.chars().filter(|c| c.is_alphanumeric()).count() >= 5);
    out
}

/// The phrases a postal address stands for: the whole value and each part between commas that has a
/// number in it (a street and its number, a postcode and its city).
fn address_phrases(value: &str) -> Vec<String> {
    let value = nfc(value);
    let value = value.as_ref();
    let mut out = Vec::new();
    for part in std::iter::once(value).chain(value.split([',', ';', '\n'])) {
        let w: Vec<String> = words(part).into_iter().map(|(_, _, w)| w).collect();
        if (2..=MAX_WORDS).contains(&w.len()) && w.iter().any(|x| x.chars().any(|c| c.is_ascii_digit())) && w.iter().any(|x| x.chars().any(char::is_alphabetic)) {
            out.push(w.join(" "));
        }
    }
    out
}

impl Known {
    /// The known contacts of the notes `(path in the vault, text)`: a note in one of the `book_folders`, or a note of
    /// the type `person` or `contact`.
    #[cfg(test)]
    pub fn from_notes<'a>(notes: impl IntoIterator<Item = (String, &'a str)>, book_folders: &[String]) -> Known {
        Known::from_notes_limited(notes, book_folders, MAX_PERSONAL_KNOWN_PHRASES)
    }

    /// [`Known::from_notes`] with at most `max` phrases: the rest is not kept and `truncated` is set (SITE-100).
    pub fn from_notes_limited<'a>(notes: impl IntoIterator<Item = (String, &'a str)>, book_folders: &[String], max: usize) -> Known {
        let mut phrases: HashSet<String> = HashSet::new();
        let mut truncated = false;
        for (path, text) in notes {
            for p in Known::phrases_of(&path, text, book_folders) {
                if phrases.len() >= max {
                    truncated = true;
                    break;
                }
                phrases.insert(p);
            }
        }
        Known::of(phrases, truncated)
    }

    /// The names and addresses that the one note `(path in the vault, text)` gives to the list.
    pub(crate) fn phrases_of(path: &str, text: &str, book_folders: &[String]) -> Vec<String> {
        if !path.to_lowercase().ends_with(".md") {
            return Vec::new();
        }
        let values = markdown::front_matter_values(text);
        let typed = values.iter().any(|(k, v)| k == "type" && v.first().is_some_and(|t| crate::note_types::known::get(&t.trim().to_lowercase()).is_some_and(|k| k.graph == Some(crate::note_types::PERSON))));
        if !typed && !book_folders.iter().any(|b| below(path, b)) {
            return Vec::new();
        }
        let mut found: Vec<String> = Vec::new();
        let mut named = false;
        for (key, vals) in &values {
            let key = key.to_lowercase();
            if NAME_KEYS.contains(&key.as_str()) {
                named = true;
                for v in vals {
                    found.extend(name_phrases(v));
                }
            } else if ADDRESS_KEYS.contains(&key.as_str()) {
                for v in vals {
                    found.extend(address_phrases(v));
                }
            }
        }
        if !named {
            let stem = path.rsplit('/').next().unwrap_or(path);
            // `Last, First` needs no reordering here: a name stands for both orders of its words
            found.extend(name_phrases(title_of(stem)));
        }
        // an address in the text: `Address: …` or `Adresse: …`
        for line in text.lines().take(2000) {
            let l = line.trim().trim_start_matches(['-', '*', ' ']);
            let lower = l.to_lowercase();
            if let Some(rest) = ["address:", "adresse:", "anschrift:"].iter().find_map(|k| lower.starts_with(k).then(|| &lower[k.len()..])) {
                found.extend(address_phrases(rest));
            }
        }
        found
    }

    /// The list made from what [`Known::phrases_of`] gave for each note of `source` before (SYNC-246): no text is read.
    pub(crate) fn from_phrases<'a>(phrases_in: impl IntoIterator<Item = &'a String>, source: &KnownSource) -> Known {
        let mut phrases: HashSet<String> = HashSet::new();
        let mut truncated = false;
        for p in phrases_in {
            if phrases.len() >= source.max {
                truncated = true;
                break;
            }
            phrases.insert(p.clone());
        }
        source.with_unread(Known::of(phrases, truncated))
    }

    /// The known contacts of the open vault (`vault.notes`), with the address books of its settings.
    pub fn of_vault(vault: &Vault, settings: &VaultSettings) -> Known {
        KnownSource::of_vault(vault, settings).read()
    }

    fn of(phrases: HashSet<String>, truncated: bool) -> Known {
        let mut lengths: Vec<usize> = phrases.iter().map(|p| p.split(' ').count()).collect();
        lengths.sort_unstable_by(|a, b| b.cmp(a));
        lengths.dedup();
        let mut sorted: Vec<&String> = phrases.iter().collect();
        sorted.sort();
        let joined = sorted.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n");
        Known { print: crate::digest::sha256_hex(joined.as_bytes()), phrases, lengths, truncated, unread: Vec::new(), unread_stamp: 0 }
    }

    /// A hash of what is looked for: a result that was stored for another set is not used.
    pub fn print(&self) -> &str {
        &self.print
    }

    /// The names and addresses of known contacts in one piece of text, longest first, none inside another.
    pub fn find(&self, text: &str) -> Vec<Hit> {
        if self.phrases.is_empty() {
            return Vec::new();
        }
        let text = nfc(text);
        let text = text.as_ref();
        let w = words(text);
        let mut out = Vec::new();
        let mut i = 0;
        while i < w.len() {
            let mut step = 1;
            for &n in self.lengths.iter().filter(|n| i + **n <= w.len()) {
                let key = w[i..i + n].iter().map(|x| x.2.as_str()).collect::<Vec<_>>().join(" ");
                if self.phrases.contains(&key) {
                    out.push(Hit { kind: Kind::KnownContact, text: text[w[i].0..w[i + n - 1].1].to_string(), normal: key });
                    step = n;
                    break;
                }
            }
            i += step;
        }
        out
    }
}

/// What [`Known`] is made from, taken from the open vault without reading anything (CHAT-526, SITE-100): the index entries of
/// its notes (shared, not copied) and the address book folders. A window takes it in one frame, in the time of walking the
/// notes, and the list itself is built later, on a worker thread, by [`KnownSource::read`]. This is the one definition of which
/// notes count: a conflict copy with an original does not (NET-015).
#[derive(Clone, Debug)]
pub struct KnownSource {
    notes: Vec<(PathBuf, Arc<NoteIndex>)>,
    books: Vec<String>,
    /// the most phrases the list keeps
    max: usize,
}

#[cfg(test)]
thread_local! {
    /// The limit of the tests that set one for a thread ([`KnownSource::limit_on_this_thread`]).
    static TEST_LIMIT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// Takes the limit of the thread off again.
#[cfg(test)]
pub struct LimitOfThread;

#[cfg(test)]
impl Drop for LimitOfThread {
    fn drop(&mut self) {
        TEST_LIMIT.with(|l| l.set(None));
    }
}

/// The most phrases a list keeps: [`MAX_PERSONAL_KNOWN_PHRASES`], or what a test set for its thread.
#[cfg(test)]
fn default_limit() -> usize {
    TEST_LIMIT.with(std::cell::Cell::get).unwrap_or(MAX_PERSONAL_KNOWN_PHRASES)
}

/// The most phrases a list keeps: [`MAX_PERSONAL_KNOWN_PHRASES`].
#[cfg(not(test))]
fn default_limit() -> usize {
    MAX_PERSONAL_KNOWN_PHRASES
}

impl KnownSource {
    /// The notes of the open vault and the address books of its settings.
    pub fn of_vault(vault: &Vault, settings: &VaultSettings) -> KnownSource {
        let notes = vault.notes.iter().filter(|(p, _)| !vault.is_shadow_copy(p)).map(|(p, n)| (p.clone(), Arc::clone(n))).collect();
        KnownSource { notes, books: settings.book_folders(), max: default_limit() }
    }

    /// The most phrases a list made now keeps.
    pub(crate) fn limit() -> usize {
        default_limit()
    }

    /// Only the notes that `keep` accepts (the contact notes, when the caller knows which they are).
    pub fn only(mut self, keep: impl Fn(&std::path::Path) -> bool) -> KnownSource {
        self.notes.retain(|(p, _)| keep(p));
        self
    }

    /// For the tests of a caller that builds the list itself (the push check of git sync): until the guard is dropped, a source made on this thread by
    /// [`KnownSource::of_vault`] has this limit, so a few notes cut the list.
    #[cfg(test)]
    pub fn limit_on_this_thread(max: usize) -> LimitOfThread {
        TEST_LIMIT.with(|l| l.set(Some(max)));
        LimitOfThread
    }

    /// A source with no notes: no contacts (tests that do not look for them).
    #[cfg(test)]
    pub fn empty() -> KnownSource {
        KnownSource { notes: Vec::new(), books: Vec::new(), max: MAX_PERSONAL_KNOWN_PHRASES }
    }

    /// The same source with a smaller limit of phrases (the tests of a list that is cut).
    #[cfg(test)]
    pub fn with_limit(mut self, max: usize) -> KnownSource {
        self.max = max;
        self
    }

    /// Build the list: reads the text of every note of the source, so it belongs on a worker thread.
    pub fn read(self) -> Known {
        let known = Known::from_notes_limited(self.notes.iter().map(|(p, n)| (rel_to_string(p), n.text.as_str())), &self.books, self.max);
        self.with_unread(known)
    }

    /// The notes of the source, for a caller that keeps what each of them gave.
    pub(crate) fn notes(&self) -> &[(PathBuf, Arc<NoteIndex>)] {
        &self.notes
    }

    /// The address book folders of the source.
    pub(crate) fn books(&self) -> &[String] {
        &self.books
    }

    /// `known` with the notes of an address book that cannot be read.
    fn with_unread(&self, mut known: Known) -> Known {
        let mut unread: Vec<(String, String)> =
            self.notes.iter().filter(|(_, n)| n.unreadable.is_some()).map(|(p, n)| (rel_to_string(p), format!("{:?}", n.mtime))).filter(|(p, _)| p.to_lowercase().ends_with(".md") && self.books.iter().any(|b| below(p, b))).collect();
        unread.sort();
        let joined: String = unread.iter().map(|(p, stamp)| format!("{p}\n{stamp}\n")).collect();
        known.unread_stamp = crate::digest::fnv(&joined);
        known.unread = unread.into_iter().map(|(p, _)| p).collect();
        known
    }
}

/// What the tests ask of the list.
#[cfg(test)]
pub(super) mod testing {
    use super::Known;

    impl Known {
        /// How many names and addresses are looked for.
        pub fn len(&self) -> usize {
            self.phrases.len()
        }

        pub fn is_empty(&self) -> bool {
            self.phrases.is_empty()
        }
    }
}
