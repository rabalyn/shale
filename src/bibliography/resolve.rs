//! Which files a note's bibliography is (EDIT-123, ADR-0039 §5): the property `bibliography:`,
//! found as the `logo:` of a book is (BOOK-019: a vault path, a file name or a wiki link), and a
//! list for several; a note without the property uses the default of the vault's settings.

use crate::markdown;
use crate::vault::Vault;
use std::path::{Path, PathBuf};

/// The files that are asked for, and what is wrong with the names that name no file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pub files: Vec<PathBuf>,
    pub problems: Vec<String>,
}

/// The vault target a value names: `refs.bib`, `lit/refs.bib`, `[[refs.bib]]` or `![[refs.bib|alias]]`.
/// A wiki link that is not quoted in the front matter reads as a list inside a list, so one pair of
/// brackets is taken off as well.
pub fn target_of(value: &str) -> String {
    let v = value.trim().trim_start_matches('!');
    let inner = v.strip_prefix("[[").and_then(|r| r.strip_suffix("]]")).or_else(|| v.strip_prefix('[').and_then(|r| r.strip_suffix(']'))).unwrap_or(v);
    inner.split('|').next().unwrap_or(inner).trim().to_string()
}

/// The names that the property `bibliography:` of a note lists; empty when it has none.
pub fn property(text: &str) -> Vec<String> {
    let values = markdown::front_matter_values(text).into_iter().find(|(k, _)| k == "bibliography").map(|(_, v)| v).unwrap_or_default();
    values.iter().map(|v| target_of(v)).filter(|t| !t.is_empty()).collect()
}

/// The one `.bib` file that is directly in the folder `dir` (`""` the vault's top); none when there are none or several (BOOK-027).
pub fn only_bib(vault: &Vault, dir: Option<&Path>) -> Option<PathBuf> {
    let dir = dir?;
    let mut found = vault.files.iter().filter(|f| f.rel.parent() == Some(dir) && f.rel.extension().is_some_and(|e| e.eq_ignore_ascii_case("bib")));
    let first = found.next()?;
    found.next().is_none().then(|| first.rel.clone())
}

/// The file that is picked for a book whose top note names no bibliography, with no default in the settings (BOOK-027): the
/// export dialog says which it is.
pub fn picked(vault: &Vault, note: Option<(&Path, &str)>, default: &str) -> Option<PathBuf> {
    let none = note.is_none_or(|(_, text)| property(text).is_empty()) && target_of(default).is_empty();
    none.then(|| only_bib(vault, note.and_then(|(rel, _)| rel.parent()))).flatten()
}

/// The files of the bibliography of the note `note` (its path and text) or, without a note, of the
/// vault's default. In a book the caller passes the top folder note (ADR-0039 §5: one bibliography
/// per book).
pub fn wanted(vault: &Vault, note: Option<(&Path, &str)>, default: &str) -> Wanted {
    wanted_with(vault, note, default, false)
}

/// [`wanted`] for a book's top folder note: with no bibliography named anywhere, the only `.bib` file of
/// the book's folder is the bibliography (BOOK-027).
pub fn wanted_book(vault: &Vault, note: Option<(&Path, &str)>, default: &str) -> Wanted {
    wanted_with(vault, note, default, true)
}

fn wanted_with(vault: &Vault, note: Option<(&Path, &str)>, default: &str, book: bool) -> Wanted {
    let mut names = note.map(|(_, text)| property(text)).unwrap_or_default();
    if names.is_empty() {
        names.extend(Some(target_of(default)).filter(|t| !t.is_empty()));
    }
    // no bibliography named anywhere: the only `.bib` file of the book's folder (BOOK-027)
    if names.is_empty() && book {
        if let Some(file) = only_bib(vault, note.and_then(|(rel, _)| rel.parent())) {
            return Wanted { files: vec![file], problems: Vec::new() };
        }
    }
    let mut out = Wanted::default();
    for name in names {
        match vault.resolve(&name, note.map(|(rel, _)| rel)) {
            Some(rel) if !out.files.contains(&rel) => out.files.push(rel),
            Some(_) => {}
            None => out.problems.push(format!("The bibliography “{name}” is not a file of the vault.")),
        }
    }
    out
}
