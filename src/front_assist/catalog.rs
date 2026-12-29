//! What the lists of the properties hold (EDIT-485 to EDIT-490), for the editor and for the properties card: the names, with a
//! short description, and the values of a property. Everything comes from the table the shell hands in (which feature reads
//! what, the lists do not know) and from the vocabulary of the search worker; no file is read.

use super::context::properties;
use super::known::fixed_values;
use crate::i18n::tr;
use crate::personal_data::{self, Known, ScanFile};
use crate::property_doc::{Holds, Property};
use crate::search_form::vocab::Vocab;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The properties the features declare (`app::property_table::ALL`).
pub(super) type Table = &'static [&'static [Property]];

/// How many values of other notes are looked at for personal data at most.
const MAX_SEEN: usize = 500;

#[cfg(test)]
thread_local! {
    /// how often a list of values was built on this thread
    pub(super) static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One value to offer: what the list shows, what is written and the grey text beside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Offer {
    pub label: String,
    pub value: String,
    pub detail: String,
}

fn offer(value: &str, detail: String) -> Offer {
    Offer { label: value.to_string(), value: value.to_string(), detail }
}

/// What the table says about `key`.
pub(super) fn find(table: Table, key: &str) -> Option<&'static Property> {
    table.iter().flat_map(|t| t.iter()).find(|p| p.key == key)
}

/// The note the lists are for.
pub(super) struct Note<'a> {
    /// vault-relative
    pub rel: &'a Path,
    pub text: &'a str,
    /// the folders of the address books
    pub books: &'a [String],
    /// the note properties of the sinks that are on: the add-ons name them, the table does not (EDIT-485)
    pub sinks: &'a [String],
}

impl Note<'_> {
    fn has(&self) -> Vec<(String, Vec<String>)> {
        properties(self.text)
    }

    /// The kinds of note it is, as [`Property::fits`] names them.
    fn kinds(&self) -> Vec<String> {
        let has = self.has();
        let mut kinds: Vec<String> = has.iter().filter(|(k, _)| k == "type").filter_map(|(_, v)| v.first()).map(|t| t.trim().to_lowercase()).collect();
        if kinds.is_empty() && crate::people::books::in_books(self.rel, self.books) {
            kinds.push("person".into());
        }
        if kinds.iter().any(|k| k == "contact") {
            kinds.push("person".into());
        }
        if has.iter().any(|(k, _)| k == "event") {
            kinds.push("meeting".into());
        }
        if has.iter().any(|(k, _)| k == "order" || k == "latex-template" || k == "thesis-part") {
            kinds.push("book".into());
        }
        kinds
    }
}

/// The names of the properties with their descriptions, without those the note has (EDIT-486): `first` (the fields of the
/// kind the note names), what fits the kind of the note, the vault's own names (most used first), then the rest.
pub(super) fn names(table: Table, vocab: &Vocab, note: &Note, first: &[(String, String)]) -> Vec<(String, String)> {
    let have: HashSet<String> = note.has().into_iter().map(|(k, _)| k).collect();
    let kinds = note.kinds();
    let all = || table.iter().flat_map(|t| t.iter()).filter(|p| !p.hidden);
    let described = |p: &Property| (p.key.to_string(), (p.about)());
    let sink = |key: &str| (key.to_string(), tr("property-sink"));
    let about = |key: &str| find(table, key).map_or_else(|| note.sinks.iter().find(|s| *s == key).map_or_else(String::new, |s| sink(s).1), |p| (p.about)());
    let fitting = all().filter(|p| p.fits.iter().any(|f| kinds.iter().any(|k| k == f))).map(described);
    let used = vocab.keys_by_use().into_iter().map(|(k, _)| (k.clone(), about(&k)));
    let mut seen = HashSet::new();
    first.iter().cloned().chain(fitting).chain(used).chain(all().map(described)).chain(note.sinks.iter().map(|s| sink(s))).filter(|(k, _)| !have.contains(k) && seen.insert(k.clone())).collect()
}

/// The values of `key` (EDIT-487 to EDIT-489), without those a list of the note holds already.
pub(super) fn values(table: Table, vocab: &Vocab, note: &Note, key: &str) -> Vec<Offer> {
    #[cfg(test)]
    BUILDS.with(|b| b.set(b.get() + 1));
    let property = find(table, key);
    if property.is_none() && note.sinks.iter().any(|s| s == key) {
        return flags();
    }
    let mut out: Vec<Offer> = match property.map(|p| p.holds) {
        Some(Holds::Person | Holds::People) => people(vocab, note),
        Some(Holds::Note) => {
            let link = linker(vocab);
            vocab.notes().iter().filter(|r| *r != note.rel).map(link).collect()
        }
        _ => match fixed_values(key) {
            Some(words) => return words.iter().map(|w| offer(w, String::new())).collect(),
            None => plain(property, vocab, note, key),
        },
    };
    let held: HashSet<String> = note.has().into_iter().filter(|(k, _)| k == key).flat_map(|(_, v)| v).flat_map(|v| targets(&v)).collect();
    out.retain(|o| !held.contains(&o.label.to_lowercase()));
    out
}

/// The values of a property that is on or off.
fn flags() -> Vec<Offer> {
    vec![offer("true", String::new()), offer("false", String::new())]
}

/// The names a value of the note stands for: the text itself, or the targets and aliases of its links, in lower case.
fn targets(value: &str) -> Vec<String> {
    let links = crate::markdown::find_links(value);
    if links.is_empty() {
        return vec![value.trim().to_lowercase()];
    }
    links.into_iter().flat_map(|l| [Some(l.target.rsplit('/').next().unwrap_or("").to_string()), l.alias].into_iter().flatten()).map(|t| t.to_lowercase()).collect()
}

fn stem(rel: &Path) -> String {
    rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Writes the link to a note: by its name when one note has it, else with its path.
fn linker(vocab: &Vocab) -> impl Fn(&PathBuf) -> Offer {
    let mut uses: HashMap<String, usize> = HashMap::new();
    for rel in vocab.notes() {
        *uses.entry(stem(rel).to_lowercase()).or_default() += 1;
    }
    move |rel| {
        let name = stem(rel);
        let folder = crate::vault::rel_to_string(rel.parent().unwrap_or(Path::new("")));
        if uses.get(&name.to_lowercase()).is_some_and(|n| *n > 1) && !folder.is_empty() {
            Offer { value: format!("[[{folder}/{name}|{name}]]"), detail: folder, label: name }
        } else {
            Offer { value: format!("[[{name}]]"), detail: folder, label: name }
        }
    }
}

/// The persons of the address books and the notes that say they are one (EDIT-488), by name.
fn people(vocab: &Vocab, note: &Note) -> Vec<Offer> {
    let prefixes = crate::people::books::prefixes(note.books);
    let is_person = |rel: &&PathBuf| match vocab.people_type(rel) {
        Some("group") => false,
        Some(_) => true,
        None => {
            let lower = crate::vault::rel_to_string(rel).to_lowercase();
            prefixes.iter().any(|p| lower.starts_with(p))
        }
    };
    let link = linker(vocab);
    let mut out: Vec<Offer> = vocab.notes().iter().filter(|r| *r != note.rel).filter(is_person).map(link).collect();
    out.sort_by_key(|o| o.label.to_lowercase());
    out
}

/// The words, the dates and the values of other notes of an ordinary property.
fn plain(property: Option<&'static Property>, vocab: &Vocab, note: &Note, key: &str) -> Vec<Offer> {
    let mut out: Vec<Offer> = Vec::new();
    match property.map(|p| p.holds) {
        Some(Holds::Flag) => return flags(),
        Some(Holds::Date) if property.is_some_and(|p| !p.hidden) => {
            for (days, about) in [(0, tr("property-today")), (1, tr("property-tomorrow"))] {
                let (y, m, d) = crate::time::civil_from_days(crate::time::today() + days);
                out.push(offer(&format!("{y:04}-{m:02}-{d:02}"), about));
            }
        }
        _ => {}
    }
    for (word, meaning) in property.map_or(&[][..], |p| p.words) {
        out.push(offer(word, meaning.map_or_else(String::new, |m| m())));
    }
    let listed: HashSet<String> = out.iter().map(|o| o.label.to_lowercase()).collect();
    let seen: Vec<String> = vocab.values_by_use(key).into_iter().map(|(v, _)| v).filter(|v| !listed.contains(&v.to_lowercase())).take(MAX_SEEN).collect();
    out.extend(free_to_offer(seen, property, vocab, note).into_iter().map(|v| offer(&v, String::new())));
    out
}

/// The values of other notes that may be offered in this note (EDIT-489): one the personal-data check would hold back (an
/// address, a phone number, the name of a contact, contact details) only where it stands already.
fn free_to_offer(seen: Vec<String>, property: Option<&Property>, vocab: &Vocab, note: &Note) -> Vec<String> {
    let private = property.is_some_and(|p| p.private);
    // one value a line, below an empty one so that no value is read as front matter
    let file = ScanFile::text("value.md", format!("\n{}", seen.join("\n")));
    let found = personal_data::scan_files_with(&[file], &[], &Known::default(), &mut |_| true).unwrap_or_default();
    let flagged: HashSet<usize> = found.iter().filter(|f| f.line > 1).map(|f| f.line - 2).collect();
    let persons: HashSet<String> = people(vocab, note).into_iter().map(|o| o.label.to_lowercase()).collect();
    seen.into_iter().enumerate().filter(|(i, v)| note.text.contains(v.as_str()) || !(private || flagged.contains(i) || persons.contains(&v.to_lowercase()))).map(|(_, v)| v).collect()
}
