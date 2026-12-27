//! The custom callout types of a vault (EDIT-162, ADR-0044): a table in `.shale/settings.json`
//! (`callout_types`) with a name, a colour, an icon from the built-in shapes and aliases. The
//! entries are checked here (`check`); the valid ones of the open vault are the list every parse
//! resolves a word through (`set`, `Kind::from_word`), after the built-in words, so **a built-in
//! word always wins**. Pure but for that one list; the settings editor is `settings/callouts.rs`.

use super::{Kind, WORDS};
use eframe::egui::Color32;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(test))]
use std::sync::RwLock;

/// The most entries that count; the ones after are skipped.
pub const MAX_TYPES: usize = 64;
/// The longest name, in characters.
pub const MAX_NAME: usize = 32;

/// One entry of the table, as written in the settings file.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct CustomType {
    /// the word of the marker, `idea` for `> [!idea]`
    pub name: String,
    /// `#rrggbb` or `#rgb`: the hue of the type
    pub colour: String,
    /// a built-in type whose shape is used; empty: `note`'s
    pub icon: String,
    /// more words that name the type
    pub aliases: Vec<String>,
}

/// A valid entry, ready to use.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    /// the name as written (its first letter in upper case is the title of a callout with none)
    pub name: String,
    pub hue: [u8; 3],
    pub icon: Kind,
    /// the words in lower case: the name, then the kept aliases
    pub words: Vec<String>,
}

/// What `check` makes of the table: the valid entries (each with the index of its row) and what is
/// wrong, per row.
#[derive(Debug, PartialEq)]
pub struct Checked {
    pub valid: Vec<(usize, Resolved)>,
    /// for each row of the table, the problems in words; empty for a row that is fine
    pub problems: Vec<Vec<String>>,
}

/// The colour of `#rgb` or `#rrggbb`.
pub fn parse_colour(s: &str) -> Option<[u8; 3]> {
    let h = s.trim().strip_prefix('#')?;
    if !h.is_ascii() {
        return None;
    }
    let nibble = |c: &str| u8::from_str_radix(c, 16).ok();
    match h.len() {
        3 => Some([0, 1, 2].map(|i| nibble(&h[i..=i]).map(|n| n * 17)).into_iter().collect::<Option<Vec<u8>>>()?.try_into().ok()?),
        6 => Some([0, 2, 4].map(|i| nibble(&h[i..i + 2])).into_iter().collect::<Option<Vec<u8>>>()?.try_into().ok()?),
        _ => None,
    }
}

/// The built-in type whose name is `icon` (an empty one is `note`).
fn shape(icon: &str) -> Option<Kind> {
    let icon = icon.trim();
    if icon.is_empty() {
        return Some(Kind::Note);
    }
    WORDS.iter().find(|(_, words)| words[0].eq_ignore_ascii_case(icon)).map(|(k, _)| *k)
}

/// Whether `word` is a built-in word (a type, an alias or `carousel`).
fn builtin(word: &str) -> bool {
    WORDS.iter().any(|(_, words)| words.iter().any(|w| w.eq_ignore_ascii_case(word)))
}

/// Whether `word` can stand in a marker: not empty, no blank, no `]`.
fn word_ok(word: &str) -> bool {
    !word.is_empty() && word.chars().count() <= MAX_NAME && !word.contains(char::is_whitespace) && !word.contains(']')
}

/// Check the table (EDIT-162): the entries that work and the problems of the rest.
pub fn check(entries: &[CustomType]) -> Checked {
    let mut valid: Vec<(usize, Resolved)> = Vec::new();
    let mut problems = vec![Vec::new(); entries.len()];
    let taken = |valid: &[(usize, Resolved)], w: &str| valid.iter().any(|(_, r)| r.words.iter().any(|x| x == w));
    for (i, e) in entries.iter().enumerate() {
        let name = e.name.trim();
        let low = name.to_lowercase();
        let p = &mut problems[i];
        if i >= MAX_TYPES {
            p.push(format!("Only the first {MAX_TYPES} types count."));
        }
        if !word_ok(name) {
            p.push(format!("The name must be one word of at most {MAX_NAME} characters, without a space or a ]."));
        } else if builtin(&low) {
            p.push(format!("\"{name}\" is a name of a built-in type; the built-in one wins. Choose another name."));
        } else if taken(&valid, &low) {
            p.push(format!("\"{name}\" is already the name of an earlier type."));
        }
        let hue = parse_colour(&e.colour);
        if hue.is_none() {
            p.push("The colour must be written #rrggbb or #rgb.".into());
        }
        let icon = shape(&e.icon);
        if icon.is_none() {
            p.push(format!("\"{}\" is not the name of a shape; use the name of a built-in type such as note, tip or bug.", e.icon.trim()));
        }
        let fatal = !p.is_empty();
        let mut words = vec![low];
        for a in &e.aliases {
            let a = a.trim().to_lowercase();
            if a.is_empty() || words.contains(&a) {
                continue;
            }
            if !word_ok(&a) {
                p.push(format!("The alias \"{a}\" is dropped: it must be one word without a space or a ]."));
            } else if builtin(&a) || taken(&valid, &a) {
                p.push(format!("The alias \"{a}\" is dropped: it is already a word of another type."));
            } else {
                words.push(a);
            }
        }
        if let (false, Some(hue), Some(icon)) = (fatal, hue, icon) {
            valid.push((i, Resolved { name: name.to_string(), hue, icon, words }));
        }
    }
    Checked { valid, problems }
}

/// The list of the open vault and the number that changes with it.
#[derive(Default)]
struct Current {
    list: Vec<Resolved>,
    generation: u64,
}

/// The last generation given out; one counter, so that no two lists ever share a number.
static LAST_GENERATION: AtomicU64 = AtomicU64::new(0);

/// The list is one per process (the open vault's). In a test build it is one per thread, because the tests run
/// as threads of one process and every frame of a test window sets it from its own vault.
#[cfg(not(test))]
static CURRENT: RwLock<Current> = RwLock::new(Current { list: Vec::new(), generation: 0 });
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

/// Make `entries` the custom types of every parse. Does nothing when the valid ones are the ones
/// already set, so a frame may call it. The generation changes when the list does.
pub fn set(entries: &[CustomType]) {
    let now: Vec<Resolved> = check(entries).valid.into_iter().map(|(_, r)| r).collect();
    if read(|c| c.list != now) {
        write(|c| {
            c.list = now;
            c.generation = LAST_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        });
    }
}

/// A new generation without a new list: the words of the attendee lists changed (CFG-095), so what was parsed is parsed again.
pub(super) fn bump() {
    write(|c| c.generation = LAST_GENERATION.fetch_add(1, Ordering::Relaxed) + 1);
}

/// A number that changes whenever the list does, for the caches of what was parsed (the folds, the
/// formatted text of the editor).
pub fn generation() -> u64 {
    read(|c| c.generation)
}

/// The custom type of a word, as a `Kind`.
pub(super) fn from_word(word: &str) -> Option<Kind> {
    read(|c| c.list.iter().position(|r| r.words.iter().any(|w| w.eq_ignore_ascii_case(word))).map(|i| Kind::Custom(i as u8)))
}

/// The custom types of the open vault, in the order of the list (for the list of types after `[!`, EDIT-169).
pub fn all() -> Vec<Resolved> {
    read(|c| c.list.clone())
}

/// The entry behind `Custom(i)`; `None` when the list is shorter now than when the note was read.
pub(super) fn get<T>(i: u8, f: impl FnOnce(&Resolved) -> T) -> Option<T> {
    read(|c| c.list.get(i as usize).map(f))
}

/// The hue of the custom type `i`.
pub(super) fn hue(i: u8) -> Option<Color32> {
    get(i, |r| Color32::from_rgb(r.hue[0], r.hue[1], r.hue[2]))
}

/// The title of a callout of the type with no title: the name, its first letter in upper case.
pub(super) fn title(name: &str) -> String {
    let mut c = name.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}
