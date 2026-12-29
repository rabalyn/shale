//! The two lists of the front matter (EDIT-310 to EDIT-314, #1295): the names of the properties and their values. They are
//! [`Source`]s of the editor's own list (`tag_assist::ListAssist`), so the popup, the keys and the pick are those of tags and citations.
//! The vocabulary of the vault comes from the search worker (QUERY-030), never from a walk on the window's thread.

use super::catalog::{self, Note, Offer, Table};
use super::context::{properties, typing_at, Spot};
use super::tex::{self, KindField};
use crate::markdown;
use crate::property_doc::Holds;
use crate::search_form::vocab::Vocab;
use crate::tag_assist::{Candidate, Source};
use crate::theme;
use eframe::egui;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// How many entries a list of values shows at most.
const MAX_ITEMS: usize = 10;

/// How many names the list of names holds at most: it scrolls, so all the names of a vault, not just the first few (EDIT-310).
const MAX_KEYS: usize = 200;

/// What the lists of the notes of a window share: the vocabulary of the vault (when it has come), whether a list asked for it, and the
/// fields of the kind the note names, read once for each name.
#[derive(Default)]
pub(super) struct Shared {
    /// what the features say of the properties they read
    pub(super) table: Table,
    /// the folders of the address books
    books: Mutex<Arc<Vec<String>>>,
    vocab: Mutex<Option<Arc<Vocab>>>,
    wanted: AtomicBool,
    kind: Mutex<Option<(String, Arc<Vec<KindField>>)>>,
    /// what the list that is open read from the disk: which list, where its word starts and the names with their hints (a list that
    /// has no match is read again by the editor on every frame; the disk is read once for it)
    disk: Mutex<Option<(&'static str, usize, DiskNames)>>,
    /// the note properties of the sinks that are on
    sinks: Mutex<Arc<Vec<String>>>,
}

/// The names a list read from the disk, with their hints.
type DiskNames = Arc<Vec<(String, String)>>;

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    pub(super) fn new(table: Table) -> Shared {
        Shared { table, ..Default::default() }
    }

    pub(super) fn set_books(&self, books: Vec<String>) {
        *locked(&self.books) = Arc::new(books);
    }

    pub(super) fn books(&self) -> Arc<Vec<String>> {
        locked(&self.books).clone()
    }

    pub(super) fn set_sinks(&self, keys: Vec<String>) {
        let mut sinks = locked(&self.sinks);
        if **sinks != keys {
            *sinks = Arc::new(keys);
        }
    }

    pub(super) fn sinks(&self) -> Arc<Vec<String>> {
        locked(&self.sinks).clone()
    }

    pub(super) fn set_vocab(&self, vocab: Option<Arc<Vocab>>) {
        *locked(&self.vocab) = vocab;
    }

    pub(super) fn vocab(&self) -> Option<Arc<Vocab>> {
        locked(&self.vocab).clone()
    }

    /// The names `read` gives for the list `what` whose word starts at `start`: read once while that list stays open.
    fn read_once(&self, what: &'static str, start: usize, read: impl FnOnce() -> Vec<(String, String)>) -> DiskNames {
        let mut disk = locked(&self.disk);
        if let Some((_, _, names)) = disk.as_ref().filter(|(w, at, _)| *w == what && *at == start) {
            return names.clone();
        }
        let names = Arc::new(read());
        *disk = Some((what, start, names.clone()));
        names
    }

    /// No list is open: what was read from the disk is forgotten.
    fn forget_disk(&self) {
        *locked(&self.disk) = None;
    }

    /// A list is open in a front matter: the vocabulary is wanted.
    pub(super) fn want(&self) {
        self.wanted.store(true, Ordering::Relaxed);
    }

    /// Was the vocabulary wanted since the last call?
    pub(super) fn take_wanted(&self) -> bool {
        self.wanted.swap(false, Ordering::Relaxed)
    }
}

/// What a list needs to know of its note.
#[derive(Clone)]
pub(super) struct Ctx {
    pub root: PathBuf,
    /// the note, vault-relative
    pub rel: PathBuf,
    pub shared: Arc<Shared>,
}

impl Ctx {
    /// The fields of the kind that the `latex-template:` of `text` names (EDIT-313); read again only when the name changes.
    fn fields(&self, text: &str) -> Arc<Vec<KindField>> {
        let choice = first_value(text, "latex-template").unwrap_or_default();
        let mut cache = locked(&self.shared.kind);
        if let Some((_, fields)) = cache.as_ref().filter(|(name, _)| *name == choice) {
            return fields.clone();
        }
        let fields = Arc::new(tex::fields_of(&self.root, &choice));
        *cache = Some((choice, fields.clone()));
        fields
    }

    /// The choices of the field `key` of the kind of the note (TEX-065); none when it is no field or lists none.
    fn choices(&self, text: &str, key: &str) -> Option<Vec<String>> {
        self.fields(text).iter().find(|f| f.key == key && !f.choices.is_empty()).map(|f| f.choices.clone())
    }
}

/// The first value of the property `key` of the front matter of `text`.
fn first_value(text: &str, key: &str) -> Option<String> {
    properties(text).into_iter().find(|(k, _)| k == key).and_then(|(_, v)| v.into_iter().next())
}

/// `all` ranked for `query`: the entries whose label matches, best match first and the order of `all` among equals, at most
/// `limit`, the entry that is exactly the query left out (there is nothing to complete).
fn ranked(query: &str, all: &[Candidate], limit: usize) -> Vec<Candidate> {
    let mut hits: Vec<(i32, &Candidate)> = all.iter().filter(|c| c.label != query).filter_map(|c| markdown::fuzzy_score(query, &c.label).map(|s| (s, c))).collect();
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    hits.into_iter().take(limit).map(|(_, c)| c.clone()).collect()
}

/// A value as it stands in the front matter: in quotes when YAML would read it as something else.
fn written(value: &str) -> String {
    let odd =
        value.contains(": ") || value.contains(" #") || value.contains([',', '[', ']', '{', '}']) || value.ends_with(':') || value.starts_with(['-', '?', '!', '&', '*', '|', '>', '\'', '"', '%', '@', '`', '#', ' ']) || value.ends_with(' ');
    if odd {
        format!("\"{value}\"")
    } else {
        value.to_string()
    }
}

fn candidate(value: &str, detail: String) -> Candidate {
    Candidate { insert: written(value), label: value.to_string(), detail, back: 0 }
}

/// The names of the properties (EDIT-310, EDIT-313, EDIT-486): the fields of the kind the note names, what fits the note, the
/// properties of the vault most used first, then the rest of what Shale reads; the ones the note has are left out. The list opens on an
/// empty line with all of them, scrolls and filters fuzzily as a name is typed.
pub(super) struct Keys(pub Ctx);

/// What the line of byte `cursor` says after it, without the blanks around.
fn rest_of_line(text: &str, cursor: usize) -> &str {
    text[cursor..].lines().next().unwrap_or("").trim()
}

impl Source for Keys {
    fn area(&self) -> &'static str {
        "front-keys"
    }

    fn query(&self, text: &str, cursor: usize) -> Option<(usize, String)> {
        let t = typing_at(text, cursor).filter(|t| t.spot == Spot::Key)?;
        // an empty line lists every name; never in front of what is written already (a name the cursor was put into, the closing
        // `---`): a pick would write into the middle of the line
        if !rest_of_line(text, cursor).is_empty() {
            return None;
        }
        self.0.shared.want();
        Some((t.start, t.typed))
    }

    fn load(&self) -> Vec<Candidate> {
        Vec::new()
    }

    fn load_in(&self, text: &str, _start: usize) -> Vec<Candidate> {
        // (until the vocabulary is there nothing is listed: the list opens when it has come, with every name in it)
        let Some(vocab) = self.0.shared.vocab() else { return Vec::new() };
        let (books, sinks) = (self.0.shared.books(), self.0.shared.sinks());
        let note = Note { rel: &self.0.rel, text, books: &books, sinks: &sinks };
        let kind: Vec<(String, String)> = self.0.fields(text).iter().map(|f| (f.key.clone(), f.label.clone())).collect();
        let names = catalog::names(self.0.shared.table, &vocab, &note, &kind);
        names.into_iter().map(|(key, detail)| Candidate { insert: format!("{key}: "), label: key, detail, back: 0 }).collect()
    }

    /// The names that begin with what is typed keep the order of the list (the vault's before the ones it does not use, EDIT-486);
    /// the other matches follow, best first.
    fn rank(&self, query: &str, all: &[Candidate]) -> Vec<Candidate> {
        // (a score above 600 is a name that begins with the text, `markdown::fuzzy_score`)
        let mut hits: Vec<(i32, &Candidate)> = all.iter().filter(|c| c.label != query).filter_map(|c| markdown::fuzzy_score(query, &c.label).map(|s| (s.min(601), c))).collect();
        hits.sort_by_key(|h| std::cmp::Reverse(h.0));
        hits.into_iter().take(MAX_KEYS).map(|(_, c)| c.clone()).collect()
    }

    fn enter_waits(&self) -> bool {
        true
    }

    fn colour(&self) -> egui::Color32 {
        theme::palette().tag
    }
}

/// The values of a property (EDIT-311 to EDIT-314). The tags of `tags:` are the tag list's (EDIT-120).
pub(super) struct Values(pub Ctx);

impl Source for Values {
    fn area(&self) -> &'static str {
        "front-values"
    }

    fn query(&self, text: &str, cursor: usize) -> Option<(usize, String)> {
        let found = self.find(text, cursor);
        if found.is_none() {
            self.0.shared.forget_disk();
        }
        found
    }

    fn load(&self) -> Vec<Candidate> {
        Vec::new()
    }

    fn load_in(&self, text: &str, start: usize) -> Vec<Candidate> {
        let Some(Spot::Value(key)) = typing_at(text, start).map(|t| t.spot) else { return Vec::new() };
        if let Some(choices) = self.0.choices(text, &key) {
            return choices.iter().map(|c| candidate(c, String::new())).collect();
        }
        match key.as_str() {
            "order" => self.order(text, start),
            "latex-template" => self.0.shared.read_once("latex-template", start, || tex::pairs(&self.0.root)).iter().map(|(pair, name)| candidate(pair, name.clone())).collect(),
            "bibliography" => self.bibliographies(),
            _ => self.offered(text, start, &key),
        }
    }

    fn rank(&self, query: &str, all: &[Candidate]) -> Vec<Candidate> {
        ranked(query, all, MAX_ITEMS)
    }

    fn enter_waits(&self) -> bool {
        true
    }

    fn colour(&self) -> egui::Color32 {
        theme::palette().tag
    }
}

impl Values {
    /// The word being typed as a value that this list takes: where it starts and what is typed.
    fn find(&self, text: &str, cursor: usize) -> Option<(usize, String)> {
        let t = typing_at(text, cursor)?;
        let Spot::Value(key) = &t.spot else { return None };
        if matches!(key.as_str(), "tags" | "tag") {
            return None;
        }
        // not in front or in the middle of a value that is there already; the end of a flow list or of its word may follow
        let rest = rest_of_line(text, cursor);
        if !rest.is_empty() && !rest.starts_with([']', ',']) {
            return None;
        }
        self.0.shared.want();
        Some((t.start, t.typed))
    }

    /// The values of an ordinary property (EDIT-487 to EDIT-489). A list of people picked right behind its name starts its first item.
    fn offered(&self, text: &str, start: usize, key: &str) -> Vec<Candidate> {
        let Some(vocab) = self.0.shared.vocab() else { return Vec::new() };
        let (books, sinks) = (self.0.shared.books(), self.0.shared.sinks());
        let so_far = closed_flow(text, start);
        let offers = catalog::values(self.0.shared.table, &vocab, &Note { rel: &self.0.rel, text: &so_far, books: &books, sinks: &sinks }, key);
        let line = text[..start].rsplit('\n').next().unwrap_or("").trim_end();
        let first_item = line.ends_with(':') && catalog::find(self.0.shared.table, key).is_some_and(|p| p.holds == Holds::People);
        offers
            .into_iter()
            .map(|Offer { label, value, detail }| {
                let insert = if first_item { format!("\n  - {}", written(&value)) } else { written(&value) };
                Candidate { insert, label, detail, back: 0 }
            })
            .collect()
    }

    /// The notes and subfolders of the folder of the note that its `order:` does not list yet (BOOK-003), by name without `.md`, in the
    /// natural order of the reading order. One folder is read, when the list opens.
    fn order(&self, text: &str, start: usize) -> Vec<Candidate> {
        let listed: HashSet<String> = properties(&closed_flow(text, start)).into_iter().filter(|(k, _)| k == "order").flat_map(|(_, v)| v).map(|v| v.trim().to_string()).collect();
        let names = self.0.shared.read_once("order", start, || {
            let mut names = siblings(&self.0.root, &self.0.rel);
            names.sort_by(|a, b| crate::pdf::book::natural_cmp(a, b));
            names.into_iter().map(|n| (n, String::new())).collect()
        });
        names.iter().filter(|(n, _)| !listed.contains(n)).map(|(n, _)| candidate(n, String::new())).collect()
    }

    /// The `.bib` files of the vault, the ones of the folder of the note first (EDIT-312).
    fn bibliographies(&self) -> Vec<Candidate> {
        let Some(vocab) = self.0.shared.vocab() else { return Vec::new() };
        let dir = self.0.rel.parent();
        let (here, elsewhere): (Vec<&PathBuf>, Vec<&PathBuf>) = vocab.bibs().iter().partition(|p| p.parent() == dir);
        here.into_iter().chain(elsewhere).map(|p| candidate(&crate::vault::rel_to_string(p), String::new())).collect()
    }
}

/// `text` with the flow list `[a, b` that the line of byte `at` opens closed (`[a, b]`): a list that is being typed is no list to the reader of
/// the front matter, and what it has so far is what is listed already.
fn closed_flow(text: &str, at: usize) -> String {
    let line_start = text[..at].rfind('\n').map_or(0, |p| p + 1);
    let line_end = text[at..].find('\n').map_or(text.len(), |p| at + p);
    let line = &text[line_start..line_end];
    if line.contains('[') && !line.contains(']') {
        format!("{}]{}", &text[..line_end], &text[line_end..])
    } else {
        text.to_string()
    }
}

/// The names of the notes and the subfolders of the folder of `rel` that a book could list: no hidden folder (`.` or `_`), at the top
/// not `exports` and `templates` (BOOK-001), not the note itself and not a folder note (BOOK-002: `index`, `README`).
fn siblings(root: &Path, rel: &Path) -> Vec<String> {
    let dir = rel.parent().unwrap_or(Path::new(""));
    let me = rel.file_stem().map(|s| s.to_string_lossy().to_lowercase());
    let Ok(entries) = std::fs::read_dir(root.join(dir)) else { return Vec::new() };
    let mut names = Vec::new();
    for e in entries.flatten().take(5000) {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(kind) = e.file_type() else { continue };
        if name.starts_with(['.', '_']) {
            continue;
        }
        if kind.is_dir() {
            if !(dir.as_os_str().is_empty() && matches!(name.as_str(), "exports" | "templates")) {
                names.push(name);
            }
        } else if kind.is_file() && Path::new(&name).extension().is_some_and(|x| x.eq_ignore_ascii_case("md")) {
            let stem = Path::new(&name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let lower = stem.to_lowercase();
            if Some(&lower) != me.as_ref() && !matches!(lower.as_str(), "index" | "readme") {
                names.push(stem);
            }
        }
    }
    names
}
