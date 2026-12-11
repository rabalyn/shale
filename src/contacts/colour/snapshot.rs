//! The colours of the people of the open vault, as one snapshot per process (the editor and the reading view paint deep in the
//! stack, like the custom callout types, EDIT-162): built from the notes when the index changes, looked up by path, e-mail, Matrix
//! id or name (PPL-002 matching, PPL-016 ids).

use super::auto::Assigned;
use super::{is_person, matrix_ids_in, own_of, Colour, Hue, Mode, Own};
use crate::import::people::{clean_name, emails_in};
use crate::vault::Vault;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// The people that have a colour, and how each is found. A person with no colour is not in it (the lookups give none for them too).
#[derive(Debug, Default, PartialEq)]
pub struct Snapshot {
    mode: Mode,
    /// every person note (PPL-004), also one with no colour: the contact card asks
    people: HashSet<PathBuf>,
    colours: HashMap<PathBuf, Colour>,
    by_email: HashMap<String, PathBuf>,
    by_matrix: HashMap<String, PathBuf>,
    by_name: HashMap<String, PathBuf>,
    /// the full path of each coloured person without its extension, lowercase and with `/` (what a link `[[Folder/Name]]` writes, PPL-013)
    by_path: HashMap<String, PathBuf>,
    /// the names (note name and aliases, as keys) that a note that is no person has too: a link by such a name may resolve to that note, so it
    /// is never coloured (PPL-013); only the full path of the person names them
    taken: HashSet<String>,
}

/// The key of a name: cleaned (`Müller, Hans` is `Hans Müller`) and lowercase, as the import matches names (PPL-002).
fn name_key(n: &str) -> String {
    clean_name(n).to_lowercase()
}

impl Snapshot {
    /// The colours of the people of `vault` (PPL-004 decides who is one). `books` are the folders of the address books; `auto` is the
    /// cached choice of the automatic colours, used in [`Mode::Auto`] only; `Mode::Off` gives a snapshot with no colour at all (it still
    /// knows who the people are).
    pub fn build(vault: &Vault, books: &[String], mode: Mode, auto: &Assigned) -> Snapshot {
        let mut s = Snapshot { mode, ..Default::default() };
        // path order, so that a key two people share belongs to the first, as in the import (PPL-002)
        let mut notes: Vec<(&PathBuf, &Arc<crate::vault::NoteIndex>)> = vault.notes.iter().filter(|(p, _)| !vault.is_shadow_copy(p)).collect();
        notes.sort_by(|a, b| a.0.cmp(b.0));
        for (path, note) in notes {
            if !is_person(path, &note.text, books) {
                let stem = path.file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                for name in std::iter::once(stem.as_str()).chain(vault.aliases_of(path).iter().map(String::as_str)) {
                    s.taken.insert(name_key(name));
                }
                continue;
            }
            s.people.insert(path.clone());
            if mode == Mode::Off {
                continue;
            }
            let own = match own_of(&note.text) {
                Own::Is(h) => Some(h),
                _ => None,
            };
            let auto = if mode == Mode::Auto && own.is_none() { auto.index_of(path).map(Hue::Named) } else { None };
            // the group colour waits for the groups of #1183 (PPL-009)
            let colour = Colour { own, group: None, auto };
            if colour.is_none() {
                continue;
            }
            s.colours.insert(path.clone(), colour);
            for e in emails_in(&note.text) {
                s.by_email.entry(e).or_insert_with(|| path.clone());
            }
            for id in matrix_ids_in(&note.text) {
                s.by_matrix.entry(id).or_insert_with(|| path.clone());
            }
            let full = crate::vault::rel_to_string(path).to_lowercase();
            s.by_path.insert(full.strip_suffix(".md").unwrap_or(&full).to_string(), path.clone());
            let stem = path.file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
            for name in std::iter::once(stem.as_str()).chain(vault.aliases_of(path).iter().map(String::as_str)) {
                s.by_name.entry(name_key(name)).or_insert_with(|| path.clone());
            }
        }
        s
    }

    /// The setting the snapshot was made under.
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Whether the note at `rel` is a person note (PPL-004).
    pub fn is_person(&self, rel: &Path) -> bool {
        self.people.contains(rel)
    }

    /// The colour of the person note at `rel`.
    pub fn of_path(&self, rel: &Path) -> Colour {
        self.colours.get(rel).copied().unwrap_or_default()
    }

    /// The colour of the person with this e-mail address (any address in the note, case ignored).
    pub fn of_email(&self, email: &str) -> Colour {
        let e = email.trim().trim_start_matches("mailto:").to_lowercase();
        self.by_email.get(&e).map_or_else(Colour::default, |p| self.of_path(p))
    }

    /// The colour of the person with this Matrix id (`@user:server`, case ignored).
    pub fn of_matrix(&self, id: &str) -> Colour {
        self.by_matrix.get(&id.trim().to_lowercase()).map_or_else(Colour::default, |p| self.of_path(p))
    }

    /// The colour of the person with this name: the name of the note or one of its aliases.
    pub fn of_name(&self, name: &str) -> Colour {
        if name.trim().is_empty() {
            return Colour::default();
        }
        self.by_name.get(&name_key(name)).map_or_else(Colour::default, |p| self.of_path(p))
    }

    /// The colour of the person a link target names (PPL-013): a full path (`Folder/Name`, with or without `.md`) or a name or alias, as
    /// the link text writes it, case ignored. Nothing for a target that names no coloured person (a web address, a relative path: the painters do not know the
    /// folder of the note), and nothing for a name that a note that is no person has too (the link may resolve to that one).
    pub fn of_link(&self, target: &str) -> Colour {
        let t = target.trim().trim_start_matches('/');
        let t = t.strip_suffix(".md").or_else(|| t.strip_suffix(".MD")).unwrap_or(t);
        if t.contains('/') {
            return self.by_path.get(&t.to_lowercase()).map_or_else(Colour::default, |p| self.of_path(p));
        }
        if self.taken.contains(&name_key(t)) {
            return Colour::default();
        }
        self.of_name(t)
    }

    /// Does any person have a colour? (A view skips every lookup when none does.)
    pub fn has_colours(&self) -> bool {
        !self.colours.is_empty()
    }

    /// How many people have a colour.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.colours.len()
    }
}

/// The snapshot of the open vault and the number that changes with it.
#[derive(Default)]
struct Current {
    snapshot: Option<Arc<Snapshot>>,
    generation: u64,
}

/// The last generation given out; one counter, so that no two snapshots ever share a number.
static LAST_GENERATION: AtomicU64 = AtomicU64::new(0);

/// One per process (the open vault's). In a test build one per thread, as the custom callout types are, because the tests run as threads
/// of one process and every frame of a test window sets it from its own vault.
#[cfg(not(test))]
static CURRENT: std::sync::RwLock<Current> = std::sync::RwLock::new(Current { snapshot: None, generation: 0 });
#[cfg(test)]
thread_local! {
    static CURRENT: std::cell::RefCell<Current> = std::cell::RefCell::new(Current::default());
}

#[cfg(not(test))]
fn read<T>(f: impl FnOnce(&Current) -> T) -> T {
    f(&CURRENT.read().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(not(test))]
fn write<T>(f: impl FnOnce(&mut Current) -> T) -> T {
    f(&mut CURRENT.write().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(test)]
fn read<T>(f: impl FnOnce(&Current) -> T) -> T {
    CURRENT.with(|c| f(&c.borrow()))
}

#[cfg(test)]
fn write<T>(f: impl FnOnce(&mut Current) -> T) -> T {
    CURRENT.with(|c| f(&mut c.borrow_mut()))
}

/// Make `snapshot` the one every view asks; the generation changes.
pub(super) fn set(snapshot: Arc<Snapshot>) {
    write(|c| {
        c.snapshot = Some(snapshot);
        c.generation = LAST_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
    });
}

/// A number that changes whenever the snapshot does, for the caches of what was drawn with it (a formatted text, a laid-out graph).
pub fn generation() -> u64 {
    read(|c| c.generation)
}

/// The snapshot of the open vault, for a view that asks many times in one pass.
pub fn snapshot() -> Arc<Snapshot> {
    current()
}

fn current() -> Arc<Snapshot> {
    read(|c| c.snapshot.clone()).unwrap_or_default()
}

/// The colour of the person note at the vault-relative path `rel` (what a link to a person note resolves to).
pub fn of_path(rel: &Path) -> Colour {
    current().of_path(rel)
}

/// Whether the note at `rel` is a person note of the open vault (PPL-004), as of the last snapshot.
pub fn is_person_note(rel: &Path) -> bool {
    current().is_person(rel)
}

/// The colour of the person a link target names (PPL-013).
pub fn of_link(target: &str) -> Colour {
    current().of_link(target)
}

/// The colour of the person with this e-mail address.
pub fn of_email(email: &str) -> Colour {
    current().of_email(email)
}

/// The colour of the person with this Matrix id.
pub fn of_matrix(id: &str) -> Colour {
    current().of_matrix(id)
}

/// The colour of the person with this name or alias.
pub fn of_name(name: &str) -> Colour {
    current().of_name(name)
}

/// The setting the colours of the open vault were made under (the card says when it is `off`).
pub fn mode() -> Mode {
    current().mode()
}
