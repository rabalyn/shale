//! What waits for the person's answer (PPL-060, ADR-0086): a field that two devices changed differently (kept in a file, [`store`]), new
//! data of a source (computed from the source's own note), and the marks of a group block (computed from the note). Nothing of it changes a
//! note by itself. [`list`] is the one function that every view, the search and the note use; it takes the notes of the index, so it reads
//! no note from disk, and it writes nothing.

pub mod answer;
pub mod store;

/// PPL-067: a note, a folder or a book was renamed or moved in Shale.
pub use store::rename as moved;

use crate::markdown;
use crate::people::books::in_books;
use crate::people::groups::{block, is_group, markers};
use crate::vault::{self, name_key, NoteIndex, Vault};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use store::{Contents, Kind, Problem, Stored};

/// The notes a list is made from, without the conflict copies of notes that are there (SYNC-133).
pub type Notes = Vec<(PathBuf, Arc<NoteIndex>)>;

/// The notes of the index of `vault`, for [`list`]; cheap, the texts are shared.
pub fn notes_of(vault: &Vault) -> Notes {
    vault.notes.iter().filter(|(rel, _)| !crate::people::groups::is_second_copy(vault, rel)).map(|(rel, n)| (rel.clone(), n.clone())).collect()
}

/// One thing that waits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// the note it is about, vault relative
    pub note: PathBuf,
    /// the note named by a waiting file is not found (PPL-067)
    pub missing: bool,
    /// the device, the source, or the group
    pub source: String,
    /// `YYYY-MM-DD`; empty when the value comes from a source's note
    pub day: String,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// a field that another device changed differently: the value kept in `stored`
    Stored {
        field: String,
        value: String,
        /// what the note says now
        current: String,
        /// how many values the field has, when it is a list of phones or addresses
        items: Option<usize>,
        stored: Box<Stored>,
        /// the note holds the field in a form that Shale does not edit
        locked: bool,
        /// the note was anonymized (ZAM-048): the value is not shown or searched, only thrown away
        anonymized: bool,
    },
    /// new data of a source (PPL-030): the person's note is `note`, the source's `from`
    New { field: String, value: String, current: String, items: Option<usize>, from: PathBuf, locked: bool },
    /// the marked lines of a group block (PPL-043)
    Block {
        group: String,
        added: Vec<String>,
        removed: Vec<String>,
        /// which of the note's blocks of this group, counted from 1, and how many there are; none for the only one (PPL-076)
        nth: Option<(usize, usize)>,
    },
    /// one person marked removed from a group
    Removed {
        group: String,
        person: String,
        /// the line holds text of the person's own, which keeps it (PPL-045)
        own_text: bool,
        nth: Option<(usize, usize)>,
    },
}

/// The list, and what was found beside it.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// waiting files that ask nothing any more (the note holds the value; a source went back to the person's own): they can be removed
    pub stale: Vec<Stale>,
    /// files in `.waiting/` that cannot be read; they are kept
    pub problems: Vec<(PathBuf, Problem)>,
}

/// A waiting file that asks nothing any more, and the note it is about.
#[derive(Clone, Debug)]
pub struct Stale {
    pub stored: Stored,
    pub note: PathBuf,
}

/// Whether the note **on disk** still says that `stale` asks nothing: the list is made from the index, which may hold text that is only
/// in a buffer (PPL-064: no value only in memory).
pub fn still_stale(root: &Path, stale: &Stale) -> bool {
    match &stale.stored.record.kind {
        // a declined value holds no value
        Kind::Declined { .. } => true,
        Kind::Field { value, .. } => vault::read_note_bytes(&root.join(&stale.note)).is_ok_and(|n| holds_value(&values_of(&n.text, &stale.stored.record.field), value)),
    }
}

fn values_of(text: &str, field: &str) -> Vec<String> {
    values(&markdown::front_matter_values(text), &[&field.to_lowercase()])
}

fn holds_value(now: &[String], waiting: &str) -> bool {
    let value = markdown::yaml_scalar(waiting);
    now.contains(&value) || (value.is_empty() && now.is_empty())
}

/// The list of the vault at `root` with the address books `books`, from the notes `notes`. A vault without waiting files, sources and marks
/// gives an empty list.
pub fn list(root: &Path, books: &[String], notes: &Notes) -> Listing {
    listing(root, books, notes, None)
}

/// The entries of [`list`] that are about the notes `only`, without working out what the other notes ask: for the answer to some
/// entries, which the window waits for.
pub fn list_for(root: &Path, books: &[String], notes: &Notes, only: &HashSet<&Path>) -> Vec<Entry> {
    listing(root, books, notes, Some(only)).entries
}

/// Whether the note `rel` is one of those a list is asked for.
fn wanted(only: Option<&HashSet<&Path>>, rel: &Path) -> bool {
    only.is_none_or(|o| o.contains(rel))
}

fn listing(root: &Path, books: &[String], notes: &Notes, only: Option<&HashSet<&Path>>) -> Listing {
    let contents = store::read_all(root, books);
    let by_path: HashMap<&Path, &NoteIndex> = notes.iter().map(|(rel, n)| (rel.as_path(), n.as_ref())).collect();
    let mut out = Listing { problems: contents.problems.clone(), ..Listing::default() };
    of_files(&contents, books, notes, &by_path, only, &mut out);
    of_sources(&contents, books, notes, &by_path, only, &mut out);
    of_blocks(notes, only, &mut out);
    out.entries.sort_by_cached_key(|e| (name_key(&title(&e.note)), e.note.clone()));
    out
}

/// Whether [`list`] can find anything at all: a book with waiting files, a source's note, or a group block with a mark. A cheap look, so
/// that a vault without any of them is not read again after every save.
pub fn anything<'a>(root: &Path, books: &[String], mut texts: impl Iterator<Item = &'a str>) -> bool {
    let words = markers::Words::current();
    books.iter().any(|b| root.join(b).join(store::DIR).is_dir()) || texts.any(|t| markdown::front_matter_head(t).contains("own-contact") || marked_group(t, &words))
}

/// Whether a group block of `text` has one of the marks that ask ([`of_blocks`]).
fn marked_group(text: &str, words: &markers::Words) -> bool {
    text.contains("[!") && block::find(text).iter().any(|b| b.items.iter().any(|i| marked(text, i, words).is_some_and(|(mark, ..)| mark != markers::Mark::Changed)))
}

/// The name of a note: its file name without `.md`.
pub fn title(rel: &Path) -> String {
    let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    markdown::strip_md_ext(&name).to_string()
}

/// The values of the keys `keys` of a note, keys given in lower case, in the order of `keys`.
fn values(front: &[(String, Vec<String>)], keys: &[&str]) -> Vec<String> {
    keys.iter().filter_map(|k| front.iter().find(|(key, _)| key == k)).flat_map(|(_, v)| v.iter()).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect()
}

/// A field of a person note that a source also writes.
struct Field {
    /// the keys of the source's note
    from: &'static [&'static str],
    /// the keys of the person note; the first is the one a new note gets
    to: &'static [&'static str],
    list: bool,
    /// how two values are compared
    same: fn(&str) -> String,
}

fn plain(v: &str) -> String {
    v.trim().to_string()
}

fn address(v: &str) -> String {
    v.trim().to_lowercase()
}

fn phone(v: &str) -> String {
    v.chars().filter(|c| !c.is_whitespace() && !"-/().".contains(*c)).collect()
}

const FIELDS: &[Field] = &[
    Field { from: &["name"], to: &["name"], list: false, same: plain },
    Field { from: &["email", "emails"], to: &["emails", "email"], list: true, same: address },
    Field { from: &["phone", "mobile"], to: &["phones", "phone", "mobile"], list: true, same: phone },
    Field { from: &["organization"], to: &["org", "organization"], list: false, same: plain },
    Field { from: &["address"], to: &["address"], list: false, same: plain },
    Field { from: &["birthday"], to: &["birthday"], list: false, same: plain },
];

/// Whether the field `key` of a person note is a list of addresses or numbers, so that a value can be added (PPL-063).
pub fn is_list_field(key: &str) -> bool {
    FIELDS.iter().any(|f| f.list && f.to.iter().any(|k| k.eq_ignore_ascii_case(key)))
}

/// Whether the note was anonymized (ZAM-048): nothing of it is asked about.
fn anonymized(front: &[(String, Vec<String>)]) -> bool {
    front.iter().any(|(k, _)| k.ends_with("-anonymized"))
}

/// What a source's value is remembered as when it was declined (PPL-065): the SHA-256 of the form two values are compared in.
pub fn declined_hash(field: &str, value: &str) -> String {
    let same = FIELDS.iter().find(|f| f.to.iter().any(|k| k.eq_ignore_ascii_case(field))).map_or(plain as fn(&str) -> String, |f| f.same);
    crate::digest::sha256_hex(same(value).as_bytes())
}

/// The note a waiting file is about: the one it names, else the one person note of the books with one of its identities (PPL-067).
fn note_of<'a>(stored: &Stored, books: &[String], notes: &'a Notes, by_path: &HashMap<&Path, &NoteIndex>) -> Option<&'a Path> {
    let wanted = &stored.record.note;
    if by_path.contains_key(wanted.as_path()) {
        return notes.iter().find(|(rel, _)| rel == wanted).map(|(rel, _)| rel.as_path());
    }
    if stored.record.identities.is_empty() {
        return None;
    }
    let mut found = notes.iter().filter(|(rel, n)| in_books(rel, books) && store::identities(&n.text).iter().any(|i| stored.record.identities.contains(i)));
    found.next().map(|(rel, _)| rel.as_path()).filter(|_| found.next().is_none())
}

fn of_files(contents: &Contents, books: &[String], notes: &Notes, by_path: &HashMap<&Path, &NoteIndex>, only: Option<&HashSet<&Path>>, out: &mut Listing) {
    for stored in &contents.stored {
        let Kind::Field { value, .. } = &stored.record.kind else { continue };
        let note = note_of(stored, books, notes, by_path);
        if !wanted(only, note.unwrap_or(&stored.record.note)) {
            continue;
        }
        let field = stored.record.field.clone();
        let index = note.and_then(|rel| by_path.get(rel));
        let values_now = index.map(|n| values_of(&n.text, &field));
        let current = values_now.as_ref().map(|v| v.join(", ")).unwrap_or_default();
        // PPL-064: what a crash between the note's write and the file's removal leaves is no question any more
        if let (Some(rel), true) = (note, values_now.as_ref().is_some_and(|v| holds_value(v, value))) {
            out.stale.push(Stale { stored: stored.clone(), note: rel.to_path_buf() });
            continue;
        }
        let anonymized = index.is_some_and(|n| anonymized(&markdown::front_matter_values(&n.text)));
        let locked = index.is_some_and(|n| !crate::properties::editable(&n.text, &field));
        let value = if anonymized { String::new() } else { markdown::yaml_scalar(value) };
        out.entries.push(Entry {
            note: note.map_or_else(|| stored.record.note.clone(), Path::to_path_buf),
            missing: note.is_none(),
            source: stored.record.source.clone(),
            day: stored.record.day.clone(),
            what: What::Stored { items: is_list_field(&field).then(|| values_now.map_or(0, |v| v.len())), field, value, current, stored: Box::new(stored.clone()), locked, anonymized },
        });
    }
}

/// The person note that the source note `from` belongs to by its `own-contact` link (ZAM-064).
fn owner<'a>(front: &[(String, Vec<String>)], notes: &HashMap<String, &'a Path>) -> Option<&'a Path> {
    let link = values(front, &["own-contact"]).into_iter().next()?;
    let inner = link.strip_prefix("[[")?.strip_suffix("]]")?;
    let target = markdown::wiki_split(inner).0.split('#').next().unwrap_or("").trim();
    notes.get(&markdown::strip_md_ext(target).to_lowercase()).copied()
}

fn of_sources(contents: &Contents, books: &[String], notes: &Notes, by_path: &HashMap<&Path, &NoteIndex>, only: Option<&HashSet<&Path>>, out: &mut Listing) {
    let paths: HashMap<String, PathBuf> = notes.iter().map(|(rel, _)| (markdown::strip_md_ext(&vault::rel_to_string(rel)).to_lowercase(), rel.clone())).collect();
    let paths: HashMap<String, &Path> = paths.iter().map(|(k, v)| (k.clone(), v.as_path())).collect();
    // what a source offers for (person, field), whether it differs or not: a declined file of it is stale when nothing differs
    let mut offered: BTreeMap<(PathBuf, String, String), bool> = BTreeMap::new();
    let mut seen: HashSet<(PathBuf, String, String)> = HashSet::new();
    let mut sources: Vec<&(PathBuf, Arc<NoteIndex>)> = notes.iter().filter(|(rel, n)| in_books(rel, books) && n.text.contains("own-contact")).collect();
    sources.sort_by(|a, b| a.0.cmp(&b.0));
    for (from, index) in sources {
        let theirs = markdown::front_matter_values(&index.text);
        let Some(person) = owner(&theirs, &paths).filter(|p| *p != from.as_path() && in_books(p, books) && wanted(only, p)) else { continue };
        let Some(note) = by_path.get(person) else { continue };
        let mine = markdown::front_matter_values(&note.text);
        if anonymized(&theirs) || anonymized(&mine) || is_group(&note.text) {
            continue;
        }
        let source = values(&theirs, &["source"]).into_iter().next().unwrap_or_else(|| title(from));
        for field in FIELDS {
            let new = values(&theirs, field.from);
            if new.is_empty() {
                continue;
            }
            let key = field.to.iter().copied().find(|k| mine.iter().any(|(m, v)| m == k && !v.is_empty())).unwrap_or(field.to[0]);
            let mut have = values(&mine, field.to);
            if have.is_empty() && key == "name" {
                have = vec![title(person)];
            }
            let differs = offered.entry((person.to_path_buf(), key.to_string(), source.clone())).or_insert(false);
            for value in new {
                let same = (field.same)(&value);
                if have.iter().any(|h| (field.same)(h) == same) {
                    continue;
                }
                *differs = true;
                let hash = declined_hash(key, &value);
                let declined =
                    contents.stored.iter().any(|s| matches!(&s.record.kind, Kind::Declined { sha256 } if *sha256 == hash) && s.record.field == key && s.record.source == source && note_of(s, books, notes, by_path) == Some(person));
                if declined || !seen.insert((person.to_path_buf(), key.to_string(), same)) {
                    continue;
                }
                out.entries.push(Entry {
                    note: person.to_path_buf(),
                    missing: false,
                    source: source.clone(),
                    day: String::new(),
                    what: What::New { field: key.to_string(), value, current: have.join(", "), items: field.list.then_some(have.len()), from: from.clone(), locked: !crate::properties::editable(&note.text, key) },
                });
            }
        }
    }
    for stored in contents.stored.iter().filter(|s| matches!(s.record.kind, Kind::Declined { .. })) {
        let Some(person) = note_of(stored, books, notes, by_path) else { continue };
        if offered.get(&(person.to_path_buf(), stored.record.field.clone(), stored.record.source.clone())) == Some(&false) {
            out.stale.push(Stale { stored: stored.clone(), note: person.to_path_buf() });
        }
    }
}

/// The marks of one block line: the mark, its day and whether the line holds other text than the person's link and Shale's marker.
fn marked(text: &str, item: &block::Item, words: &markers::Words) -> Option<(markers::Mark, String, bool)> {
    let line = text.get(item.line.clone())?;
    let link = item.link.start.checked_sub(item.line.start)?..item.link.end.checked_sub(item.line.start)?;
    let markers::Around::Marker { range, kept, mark, date } = markers::around(line, link, words) else { return None };
    Some((mark, date, own_text(line, &range, &kept)))
}

/// Whether a marked line holds other text than the link and Shale's marker, `range` being the marker.
fn own_text(line: &str, range: &std::ops::Range<usize>, kept: &str) -> bool {
    let before = line.get(..range.start).unwrap_or_default().trim_start().trim_start_matches(['>', ' ']);
    !kept.trim().is_empty() || !matches!(before.trim(), "-" | "*" | "+") || !line.get(range.end..).unwrap_or_default().trim().is_empty()
}

fn of_blocks(notes: &Notes, only: Option<&HashSet<&Path>>, out: &mut Listing) {
    let words = markers::Words::current();
    for (rel, index) in notes.iter().filter(|(rel, n)| wanted(only, rel) && n.text.contains("[!")) {
        block_entries(rel, &index.text, &words, &mut out.entries);
    }
}

/// Whether the group block that the row `entry` is about still asks the same in `text`, the note as it is now: its number among the
/// blocks of the group and its added and removed people (PPL-076). True for a row that is about no block.
fn still_asks(text: &str, entry: &Entry) -> bool {
    if !matches!(entry.what, What::Block { .. } | What::Removed { .. }) {
        return true;
    }
    let mut now = vec![];
    block_entries(&entry.note, text, &markers::Words::current(), &mut now);
    now.iter().any(|e| e.what == entry.what)
}

/// The rows of the marks of the group blocks of the note `rel` with the text `text`.
fn block_entries(rel: &Path, text: &str, words: &markers::Words, out: &mut Vec<Entry>) {
    let blocks = block::find(text);
    for (at, found) in blocks.iter().enumerate() {
        let total = blocks.iter().filter(|b| b.group == found.group).count();
        let nth = (total > 1).then(|| (blocks[..=at].iter().filter(|b| b.group == found.group).count(), total));
        let (mut added, mut removed, mut day) = (vec![], vec![], String::new());
        for item in &found.items {
            let Some((mark, date, own_text)) = marked(text, item, words) else { continue };
            match mark {
                markers::Mark::Added => added.push(item.target.clone()),
                markers::Mark::Removed => {
                    out.push(Entry { note: rel.to_path_buf(), missing: false, source: found.group.clone(), day: date.clone(), what: What::Removed { group: found.group.clone(), person: item.target.clone(), own_text, nth } });
                    removed.push(item.target.clone());
                }
                markers::Mark::Changed => continue,
            }
            day = day.max(date);
        }
        if !added.is_empty() || !removed.is_empty() {
            out.push(Entry { note: rel.to_path_buf(), missing: false, source: found.group.clone(), day, what: What::Block { group: found.group.clone(), added, removed, nth } });
        }
    }
}

#[cfg(test)]
mod answer_tests;
#[cfg(test)]
pub(crate) mod leak_fixture;
#[cfg(test)]
mod waiting_tests;
