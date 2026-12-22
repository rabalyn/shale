//! The names of the vault that a person types to find a note: file names, paths, titles and aliases,
//! each normalised once ([`crate::vault::name_key`]) and kept until the names of the vault change
//! (PERF-040, #1104). The quick switcher, the file picker and the `[[` list score what is typed
//! against these keys, so a keystroke normalises the typed text once and no name at all.

use crate::markdown;
use crate::vault::{name_key, rel_to_string, Vault};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What is typed, normalised once. An empty text matches every name with the score 0, as
/// [`markdown::fuzzy_score`] does.
pub struct Needle(String);

impl Needle {
    pub fn new(typed: &str) -> Needle {
        Needle(if typed.is_empty() { String::new() } else { name_key(typed) })
    }

    /// The score of a name given as its key (the same number as `fuzzy_score(typed, name)`).
    pub fn score(&self, key: &str) -> Option<i32> {
        #[cfg(test)]
        SCORED.with(|c| c.set(c.get() + 1));
        if self.0.is_empty() {
            return Some(0);
        }
        markdown::fuzzy_score_key(&self.0, key)
    }
}

#[cfg(test)]
thread_local! {
    /// How many names were scored on this thread (tests count work, never time).
    static SCORED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times the names of a vault were collected on this thread.
    static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The number of names scored on this thread so far (tests).
#[cfg(test)]
pub fn scored() -> usize {
    SCORED.with(std::cell::Cell::get)
}

/// The number of times the names of a vault were collected on this thread so far (tests).
#[cfg(test)]
pub fn built() -> usize {
    BUILT.with(std::cell::Cell::get)
}

/// A file of the vault with the keys of the names it is found by.
pub struct NamedFile {
    pub rel: PathBuf,
    /// the name shown for it ([`crate::vault::FileEntry::display_name`])
    pub shown: String,
    pub shown_key: String,
    /// the name a link uses (`link_name`)
    pub link_key: String,
    /// the path in the vault, as `/` text
    pub path_key: String,
}

/// A title or an alias of a note, with its key.
pub struct NamedTitle {
    pub text: String,
    pub key: String,
    pub rel: PathBuf,
    /// the note's place in [`Names::files`], when it is a file of the vault
    pub file: Option<usize>,
}

/// The names of one state of one vault.
#[derive(Default)]
pub struct Names {
    pub files: Vec<NamedFile>,
    /// the title lines and `title:` properties, in the order of [`Vault::all_titles`]
    pub titles: Vec<NamedTitle>,
    /// the aliases, in the order of [`Vault::all_aliases`]
    pub aliases: Vec<NamedTitle>,
}

impl Names {
    /// Collect the names of `vault`: one pass over its files, one over its titles and one over its aliases.
    pub fn of(vault: &Vault) -> Names {
        #[cfg(test)]
        BUILT.with(|c| c.set(c.get() + 1));
        let files: Vec<NamedFile> = vault
            .files
            .iter()
            .map(|f| {
                let shown = f.display_name();
                NamedFile { rel: f.rel.clone(), shown_key: name_key(&shown), shown, link_key: name_key(&f.link_name), path_key: name_key(&rel_to_string(&f.rel)) }
            })
            .collect();
        let pos: HashMap<&Path, usize> = files.iter().enumerate().map(|(i, f)| (f.rel.as_path(), i)).collect();
        let named = |(text, rel): (&str, &Path)| NamedTitle { key: name_key(text), text: text.to_string(), rel: rel.to_path_buf(), file: pos.get(rel).copied() };
        let titles = vault.all_titles().into_iter().map(|(t, p)| named((t.as_str(), p))).collect();
        let aliases = vault.all_aliases().into_iter().map(named).collect();
        Names { files, titles, aliases }
    }

    /// Does a title of a note have this key?
    pub fn has_title(&self, key: &str) -> bool {
        self.titles.iter().any(|t| t.key == key)
    }

    /// Does an alias of a note have this key?
    pub fn has_alias(&self, key: &str) -> bool {
        self.aliases.iter().any(|t| t.key == key)
    }
}

/// The state of the vault that [`Names`] depend on: the vault, and its files, titles and aliases
/// (`index_epoch`: a key typed into plain prose changes none of them, EDIT-194).
pub fn stamp(vault: &Vault) -> (u64, u64) {
    (vault.uid, vault.index_epoch())
}

/// The names of the open vault, collected again only when [`stamp`] changes.
#[derive(Default)]
pub struct Cache {
    made: Option<((u64, u64), Names)>,
}

impl Cache {
    pub fn get(&mut self, vault: &Vault) -> &Names {
        let now = stamp(vault);
        if self.made.as_ref().is_none_or(|(s, _)| *s != now) {
            self.made = Some((now, Names::of(vault)));
        }
        &self.made.as_ref().expect("made above").1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: PERF-040
    #[test]
    fn perf_040_a_score_by_keys_is_the_fuzzy_score_of_the_texts() {
        let names = ["Übersicht", "übersicht", "Cafe\u{301}", "Caf\u{e9}", "Straße", "STRASSE", "a/b/Plan", "Plan", "", "x"];
        for q in ["", "ü", "Ü", "cafe", "Cafe\u{301}", "Caf\u{e9}", "plan", "PLAN", "a/b", "ß", "pn", "zz", " "] {
            for c in names {
                assert_eq!(Needle::new(q).score(&name_key(c)), markdown::fuzzy_score(q, c), "{q:?} in {c:?}");
            }
        }
    }

    // spec: PERF-040
    #[test]
    fn perf_040_the_names_are_collected_again_only_when_the_names_of_the_vault_change() {
        let d = test_dir::TestDir::new("name-match-cache");
        std::fs::write(d.join("A.md"), "x\nhello\n").unwrap();
        let mut v = Vault::open(&d).unwrap();
        let (mut cache, b) = (Cache::default(), built());
        assert_eq!(cache.get(&v).files.len(), 1);
        cache.get(&v);
        assert_eq!(built() - b, 1, "twice the same vault: collected once");
        v.set_note_text(Path::new("A.md"), "x\nhelloo\n");
        cache.get(&v);
        assert_eq!(built() - b, 1, "a key typed into plain prose");
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("B.md"), "x\n").unwrap();
        assert_eq!(cache.get(&v).files.len(), 2);
        v.set_note_text(Path::new("B.md"), "---\ntitle: Bee\n---\nx\n");
        assert_eq!(cache.get(&v).titles.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["Bee"]);
        assert_eq!(built() - b, 3, "a new file and a new title each collect the names again");
    }
}
