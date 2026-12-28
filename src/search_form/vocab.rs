//! What the vault knows for the lists of the form (QUERY-029): the tags, the names of the
//! properties and the values seen for each name. It is built from a [`Snapshot`] on the search
//! worker, never on the window's thread (QUERY-030).

use super::key_ok;
use crate::markdown;
use crate::search_all::{Lease, Request, SearchWorker, Snapshot};
use crate::vault::Vault;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The properties Shale stamps on a note: a day and a time is no value to filter for (equality).
const STAMPS: [&str; 2] = ["created", "modified"];

/// What the vault knows: the tags, the folders, the names of the properties and, for each, the values that stand
/// in the front matter of the notes. Every list is sorted without regard to case.
#[derive(Default)]
pub struct Vocab {
    pub(super) tags: Vec<String>,
    /// the folders that hold a note, nested ones too, each with its trailing `/`
    pub(super) folders: Vec<String>,
    pub(super) keys: Vec<String>,
    pub(super) values: HashMap<String, Vec<String>>,
    /// in how many notes each property name stands (the editor lists the most used first, EDIT-310)
    key_uses: HashMap<String, usize>,
    /// how many notes have each value of each property
    value_uses: HashMap<String, HashMap<String, usize>>,
    /// the `.bib` files of the vault, as vault paths in the vault's order (EDIT-312)
    bibs: Vec<PathBuf>,
    /// the Markdown notes of the vault, as vault paths in the vault's order (EDIT-488)
    notes: Vec<PathBuf>,
    /// the notes that say they are a person, a contact or a group, with that word (EDIT-488)
    types: HashMap<PathBuf, &'static str>,
}

/// The `type:` words the lists of the properties ask for.
const PEOPLE_TYPES: [&str; 3] = ["person", "contact", "group"];

/// Which of [`PEOPLE_TYPES`] the front matter says, if any.
fn people_type(front: &[(String, Vec<String>)]) -> Option<&'static str> {
    let (_, values) = front.iter().find(|(k, _)| k == "type")?;
    let first = values.first()?.trim();
    PEOPLE_TYPES.into_iter().find(|t| first.eq_ignore_ascii_case(t))
}

/// Sort without regard to case (then by case, so that the order is the same every time) and drop
/// the entries that are the same word in another case.
fn tidy(set: HashSet<String>) -> Vec<String> {
    let mut v: Vec<String> = set.into_iter().collect();
    v.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| a.cmp(b)));
    v.dedup_by(|a, b| a.to_lowercase() == b.to_lowercase());
    v
}

/// Add the folders `rel` is in (`a/b/c.md`: `a/`, `a/b/`), as a query writes them. A folder with a
/// quote in its name is left out: the language has no way to say it.
fn folders_of(rel: &std::path::Path, out: &mut HashSet<String>) {
    let text = rel.to_string_lossy().replace('\\', "/");
    for (i, _) in text.match_indices('/') {
        let folder = &text[..=i];
        if !folder.contains('"') {
            out.insert(folder.to_string());
        }
    }
}

impl Vocab {
    /// Read the tags (as indexed) and the front matter of the notes of `snapshot`. A property's
    /// name is one the language reads (`key_ok`), and not `created` or `modified`; a value is one
    /// a query can say (no quote, not starting with `//`). A list value gives one entry for each
    /// item, as the query matcher reads it. None when `cancel` was set (the request was given up).
    pub fn of(snapshot: &Snapshot, cancel: &AtomicBool) -> Option<Vocab> {
        let mut tags = HashSet::new();
        let mut keys = HashSet::new();
        let mut folders = HashSet::new();
        let mut values: HashMap<String, HashSet<String>> = HashMap::new();
        let (mut key_uses, mut value_uses): (HashMap<String, usize>, HashMap<String, HashMap<String, usize>>) = Default::default();
        let (mut bibs, mut notes, mut types) = (Vec::new(), Vec::new(), HashMap::new());
        for snap in &snapshot.notes {
            if snap.file.rel.extension().is_some_and(|e| e.eq_ignore_ascii_case("bib")) {
                bibs.push(snap.file.rel.clone());
            }
        }
        for snap in snapshot.notes.iter().filter(|n| n.note.is_some()) {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            folders_of(&snap.file.rel, &mut folders);
            let Some(note) = snap.note.as_ref() else { continue };
            tags.extend(note.tags.iter().cloned());
            let front = markdown::front_matter_values(&note.text);
            if snap.file.rel.extension().is_some_and(|e| e.eq_ignore_ascii_case("md")) {
                notes.push(snap.file.rel.clone());
                if let Some(t) = people_type(&front) {
                    types.insert(snap.file.rel.clone(), t);
                }
            }
            for (key, items) in front {
                if !key_ok(&key) || STAMPS.contains(&key.to_ascii_lowercase().as_str()) {
                    continue;
                }
                let seen = values.entry(key.clone()).or_default();
                let words: HashSet<&str> = items.iter().map(|v| v.trim()).filter(|v| !v.is_empty() && !v.contains('"') && !v.starts_with("//")).collect();
                let counts = value_uses.entry(key.clone()).or_default();
                for w in &words {
                    *counts.entry(w.to_string()).or_default() += 1;
                }
                seen.extend(words.into_iter().map(str::to_string));
                *key_uses.entry(key.clone()).or_default() += 1;
                keys.insert(key);
            }
        }
        Some(Vocab { tags: tidy(tags), folders: tidy(folders), keys: tidy(keys), values: values.into_iter().map(|(k, v)| (k, tidy(v))).collect(), key_uses, value_uses, bibs, notes, types })
    }

    /// The Markdown notes of the vault, as vault paths (EDIT-488).
    pub fn notes(&self) -> &[PathBuf] {
        &self.notes
    }

    /// `person`, `contact` or `group` when the note says so.
    pub fn people_type(&self, rel: &std::path::Path) -> Option<&'static str> {
        self.types.get(rel).copied()
    }

    pub(super) fn entries(&self, slot: super::complete::Slot, key: &str) -> &[String] {
        use super::complete::Slot;
        match slot {
            Slot::Tag => &self.tags,
            Slot::Folder => &self.folders,
            Slot::Key => &self.keys,
            Slot::Value => self.values.get(key).map_or(&[][..], Vec::as_slice),
        }
    }
}

impl Vocab {
    /// The names of the properties with the number of notes that have each, the most used first, then by name (EDIT-310).
    pub fn keys_by_use(&self) -> Vec<(String, usize)> {
        let mut keys: Vec<(String, usize)> = self.keys.iter().map(|k| (k.clone(), self.key_uses.get(k).copied().unwrap_or(0))).collect();
        keys.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        keys
    }

    /// The values seen for the property `key` with the number of notes that have each, the most used first, then by name (EDIT-314).
    pub fn values_by_use(&self, key: &str) -> Vec<(String, usize)> {
        let uses = self.value_uses.get(key);
        let mut values: Vec<(String, usize)> = self.values.get(key).into_iter().flatten().map(|v| (v.clone(), uses.and_then(|u| u.get(v)).copied().unwrap_or(0))).collect();
        values.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
        values
    }

    /// The `.bib` files of the vault, as vault paths (EDIT-312).
    pub fn bibs(&self) -> &[PathBuf] {
        &self.bibs
    }
}

/// The vocabulary of one owner, kept up to date on the search worker (QUERY-030): asked for when [`Feed::sync`] is called, taken in
/// when it has come, and the previous one listed while a new state of the vault is built.
#[derive(Default)]
pub struct Feed {
    /// what the vault knew when it was last built, and for which state of the vault
    vocab: Option<((u64, u64), Arc<Vocab>)>,
    /// the request on the search worker: for which state of the vault, and its number
    asked: Option<((u64, u64), u64)>,
    /// the queue of this owner on the worker
    queue: Option<Lease>,
}

impl Feed {
    /// Has the vocabulary been asked for at all (a vocabulary that was needed once is built again when the vault changed)?
    pub fn started(&self) -> bool {
        self.vocab.is_some() || self.asked.is_some()
    }

    /// Is the first vocabulary on its way, with nothing to list until it comes?
    pub fn loading(&self) -> bool {
        self.vocab.is_none() && self.asked.is_some()
    }

    /// Is a vocabulary on its way?
    pub fn busy(&self) -> bool {
        self.asked.is_some()
    }

    pub fn vocab(&self) -> Option<&Arc<Vocab>> {
        self.vocab.as_ref().map(|v| &v.1)
    }

    /// For which state of the vault the vocabulary was built.
    pub fn stamp(&self) -> Option<(u64, u64)> {
        self.vocab.as_ref().map(|v| v.0)
    }

    /// Ask the search worker for the vocabulary of the vault as it is now, when it is not there or on its way, and take it in when
    /// it has come. A request for an older state of the vault is replaced at once by the new one, so its answer is never used.
    /// True when a vocabulary came in.
    pub fn sync(&mut self, vault: &Vault, worker: &mut SearchWorker) -> bool {
        let stamp = (vault.uid, vault.generation);
        let queue = self.queue.get_or_insert_with(|| worker.lease()).slot;
        if self.asked.is_some_and(|(at, _)| at != stamp) || (self.asked.is_none() && self.stamp() != Some(stamp)) {
            let id = worker.submit(queue, Request::vocabulary(vault.search_snapshot()));
            self.asked = Some((stamp, id));
        }
        let Some((at, id)) = self.asked else { return false };
        let answer = worker.take(queue, id);
        if let Some(vocab) = answer.as_ref().and_then(|f| f.vocab.clone()) {
            self.vocab = Some((at, vocab));
        } else if answer.is_some() || worker.gave_up(queue, id) {
            // (a build that ended without an answer, or that failed because of an error in Shale, is not asked again for the same state: the lists stay as they were, CRASH-012)
            let old = self.vocab.take().map(|v| v.1);
            self.vocab = Some((at, old.unwrap_or_default()));
        } else {
            return false;
        }
        self.asked = None;
        true
    }
}
