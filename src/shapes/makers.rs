//! Whose shapes a drawing shows (SHAPE-111 to SHAPE-113): what the labels of its devices say, what the installed libraries say for a
//! device without those keys, as a sorted list and as the sentence in pieces. It knows no format of a drawing, no view and no export.
//!
//! The labels of a drawing are hostile: every text is plain already (SHAPE-065), an address is a link only when it is a plain
//! `http` or `https` one without a user name, and it is written out as it is followed.

use super::{load, Catalogue, Origin, Package};
use crate::http_curl::Origin as WebOrigin;
use crate::i18n::{tr, tr_args};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::OnceLock;

/// What one device or fitted board of a drawing says about where it comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    /// an add-on's id or "vault"; none in a label without it
    pub origin: Option<String>,
    /// the folder of the library, the first part of the shape id
    pub folder: String,
    pub maker: Option<String>,
    pub url: Option<String>,
}

/// What an installed library says about its maker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Library {
    pub origin: String,
    pub folder: String,
    pub name: String,
    /// empty when the library names none
    pub maker: String,
    pub url: Option<String>,
    pub notice: BTreeMap<String, String>,
    pub source: String,
}

impl Library {
    /// The notice in the language `tag`, else in English.
    pub fn notice_in(&self, tag: &str) -> Option<&str> {
        super::model::in_language(&self.notice, tag)
    }
}

/// The installed libraries as far as this module asks: plain data, which may be empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Libraries(pub Vec<Library>);

impl Libraries {
    pub fn of(catalogue: &Catalogue) -> Libraries {
        let library = |s: &super::Set| Library { origin: s.origin.word().to_string(), folder: s.id.clone(), name: s.name.clone(), maker: s.maker.clone(), url: s.maker_url.clone(), notice: s.notice.clone(), source: s.source.clone() };
        Libraries(catalogue.sets.iter().map(library).collect())
    }

    /// The library a mark means. Without an origin in the label only a folder that one library has counts.
    pub fn find(&self, mark: &Mark) -> Option<&Library> {
        let mut same = self.0.iter().filter(|l| l.folder == mark.folder && mark.origin.as_ref().is_none_or(|o| *o == l.origin));
        same.next().filter(|_| same.next().is_none())
    }
}

static NO_LIBRARIES: Libraries = Libraries(Vec::new());

/// Where an export asks for the libraries (SHAPE-113): those of the vault and of every installed add-on, switched on or off.
/// Their `set.toml` files are read once, when a mark first needs them, in the job that asks; a clone of the handle reads nothing
/// again.
#[derive(Debug)]
pub struct Lookup {
    vault: PathBuf,
    packages: Vec<Package>,
    read: OnceLock<Libraries>,
}

impl Lookup {
    /// `packages`: what every installed add-on ships, on or off.
    pub fn new(vault: PathBuf, packages: Vec<Package>) -> Lookup {
        Lookup { vault, packages, read: OnceLock::new() }
    }

    /// With the libraries already read, by the window's shelf.
    pub fn seeded(vault: PathBuf, packages: Vec<Package>, libraries: Libraries) -> Lookup {
        Lookup { vault, packages, read: OnceLock::from(libraries) }
    }

    /// The libraries, when they were read.
    pub fn known(&self) -> Option<&Libraries> {
        self.read.get()
    }

    /// The same without any reading to come: for a count on the UI thread.
    pub fn as_read(&self) -> Lookup {
        Lookup::seeded(self.vault.clone(), Vec::new(), self.known().cloned().unwrap_or_default())
    }

    /// What `marks` need: nothing is read when each keeps its maker and the address, or says that it has none.
    pub fn of(&self, marks: &[Mark]) -> &Libraries {
        let lacks = |m: &Mark| m.maker.as_ref().is_none_or(|maker| !maker.is_empty() && m.url.is_none());
        if !marks.iter().any(lacks) {
            return &NO_LIBRARIES;
        }
        self.read.get_or_init(|| load::makers(load::scan(&self.vault, &self.packages)))
    }
}

/// An address as it is written out and, when it may be opened, where a click goes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Address {
    pub shown: String,
    pub link: Option<String>,
}

impl Address {
    fn of(raw: &str) -> Option<Address> {
        let plain = super::clean(raw);
        if plain.is_empty() {
            return None;
        }
        Some(match web_address(raw) {
            Some(link) => {
                // a short form only of `https`; a lone "/" says nothing
                let short = link.strip_prefix("https://").unwrap_or(&link);
                let after = link.split_once("://").map_or("", |(_, rest)| rest);
                let bare = after.find('/') == Some(after.len().wrapping_sub(1));
                Address { shown: if bare { short.trim_end_matches('/') } else { short }.to_string(), link: Some(link) }
            }
            None => Address { shown: plain, link: None },
        })
    }
}

/// `raw` as the address a click leads to, when it is an `http` or `https` address with a host, without a user name,
/// and plain ASCII after the host. A host in other letters is written in its `xn--` form.
fn web_address(raw: &str) -> Option<String> {
    let origin = WebOrigin::parse(raw).ok()?;
    let rest = raw.trim().split_once("://")?.1;
    let tail = &rest[rest.find(['/', '?', '#']).unwrap_or(rest.len())..];
    if !tail.chars().all(|c| c.is_ascii_graphic()) {
        return None;
    }
    let slash = if tail.starts_with('/') { "" } else { "/" };
    Some(format!("{}://{}{slash}{tail}", origin.scheme, origin.label()))
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Who {
    Maker(String),
    /// a library that is not there (or cannot be read) and whose maker the drawing does not name
    Library(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub who: Who,
    pub address: Option<Address>,
}

/// Who one mark names, if anyone. What the drawing keeps comes first; a library stands in for what it does not keep, and an installed
/// one without a maker names nobody.
fn resolve(mark: &Mark, libraries: &Libraries) -> Option<(Who, Option<Address>)> {
    let library = libraries.find(mark);
    let address = |url: Option<&str>| url.and_then(Address::of);
    if let Some(maker) = &mark.maker {
        if maker.is_empty() {
            return None;
        }
        // the library's address only when it speaks of the same maker
        let url = mark.url.as_deref().or_else(|| library.filter(|l| l.maker == *maker).and_then(|l| l.url.as_deref()));
        return Some((Who::Maker(maker.clone()), address(url)));
    }
    match library {
        Some(library) => (!library.maker.is_empty()).then(|| (Who::Maker(library.maker.clone()), address(library.url.as_deref()))),
        None => Some((Who::Library(mark.folder.clone()), None)),
    }
}

impl Who {
    /// The name as the line and the window write it.
    pub fn name(&self) -> String {
        match self {
            Who::Maker(name) => name.clone(),
            Who::Library(folder) => tr_args("credits-library", &[("name", folder)]),
        }
    }
}

/// What the window of the notices holds, exactly those the line names: the installed libraries of them by their names, and
/// those whose library is not installed as the line names them.
pub fn noticed<'a>(marks: &[Mark], libraries: &'a Libraries) -> (BTreeMap<&'a str, &'a Library>, Vec<Entry>) {
    let installed = marks.iter().filter(|m| resolve(m, libraries).is_some()).filter_map(|m| libraries.find(m));
    let missing: Vec<Mark> = marks.iter().filter(|m| libraries.find(m).is_none()).cloned().collect();
    (installed.map(|l| (l.name.as_str(), l)).collect(), list(&missing, libraries))
}

/// Everyone the marks name, once each, sorted by name; makers before libraries. One name with two addresses stands twice; without an
/// address only when no address is known for it.
pub fn list(marks: &[Mark], libraries: &Libraries) -> Vec<Entry> {
    let found: BTreeSet<(Who, Option<Address>)> = marks.iter().filter_map(|m| resolve(m, libraries)).collect();
    let addressed: BTreeSet<&Who> = found.iter().filter(|(_, a)| a.is_some()).map(|(w, _)| w).collect();
    let kept = found.iter().filter(|(who, a)| a.is_some() || !addressed.contains(who));
    let mut entries: Vec<Entry> = kept.map(|(who, address)| Entry { who: who.clone(), address: address.clone() }).collect();
    entries.sort_by_cached_key(|e| match &e.who {
        Who::Maker(name) => (false, name.to_lowercase()),
        Who::Library(name) => (true, name.to_lowercase()),
    });
    entries
}

/// A part of the sentence: every view and export builds its own lines from these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    /// an address in brackets, with the punctuation that follows it: written `(shown` + `after`, never broken apart
    Address {
        shown: String,
        url: Option<String>,
        after: String,
    },
}

/// How many names are written at most, so that a hostile file cannot fill a page.
pub const MOST_NAMED: usize = 100;

/// The sentences: the makers, each with their written-out address, and once whose the names are; then, as a sentence of its own,
/// the folders of the libraries whose maker is not known. Empty for nobody; at most [`MOST_NAMED`] names over both.
pub fn sentence(entries: &[Entry]) -> Vec<Piece> {
    let (makers, unknown): (Vec<&Entry>, Vec<&Entry>) = entries.iter().partition(|e| matches!(e.who, Who::Maker(_)));
    let shown = makers.len().min(MOST_NAMED);
    let folders = unknown.iter().take(MOST_NAMED - shown).filter_map(|e| match &e.who {
        Who::Library(folder) => Some(tr_args("credits-quoted", &[("name", folder)])),
        Who::Maker(_) => None,
    });
    let folders: Vec<String> = folders.collect();
    let left = entries.len() - shown - folders.len();
    let more = || tr_args("credits-more", &[("count", &left.to_string())]);
    let (mut pieces, mut text): (Vec<Piece>, String) = (Vec::new(), String::new());
    if shown > 0 {
        text = format!("{} ", tr("credits-shapes"));
        for (i, entry) in makers.iter().take(shown).enumerate() {
            if i > 0 {
                punctuate(&mut pieces, &mut text, ',');
                text.push(' ');
            }
            text.push_str(&entry.who.name());
            let Some(address) = &entry.address else { continue };
            text.push(' ');
            pieces.push(Piece::Text(std::mem::take(&mut text)));
            pieces.push(Piece::Address { shown: address.shown.clone(), url: address.link.clone(), after: ")".into() });
        }
        if left > 0 && folders.is_empty() {
            punctuate(&mut pieces, &mut text, ',');
            text.push(' ');
            text.push_str(&more());
        }
        punctuate(&mut pieces, &mut text, '.');
        text.push(' ');
        text.push_str(&tr("credits-marks"));
    }
    if !folders.is_empty() {
        let mut names = folders.join(", ");
        if left > 0 {
            names = format!("{names}, {}", more());
        }
        if shown > 0 {
            text.push(' ');
        }
        text.push_str(&tr_args("credits-unknown", &[("names", &names)]));
    }
    if !text.is_empty() {
        pieces.push(Piece::Text(text));
    }
    pieces
}

/// Punctuation stays with what it ends: with the closing bracket of an address when one was just written.
fn punctuate(pieces: &mut [Piece], text: &mut String, mark: char) {
    match pieces.last_mut() {
        Some(Piece::Address { after, .. }) if text.is_empty() => after.push(mark),
        _ => text.push(mark),
    }
}

/// What a drawing that is put into a file names: a value to be used, so that no export forgets the line (SHAPE-113).
#[must_use]
#[derive(Default)]
pub struct Drawn(pub Vec<Mark>);

impl Drawn {
    pub fn add(&mut self, other: Drawn) {
        self.0.extend(other.0);
    }

    /// The line below the picture; empty when it names nobody.
    pub fn line(self, makers: &Lookup) -> Vec<Piece> {
        sentence(&list(&self.0, makers.of(&self.0)))
    }
}

/// The word of an origin as a label writes it.
impl Origin {
    pub fn word(&self) -> &str {
        match self {
            Origin::Addon(id) => id,
            Origin::Vault => "vault",
        }
    }
}

#[cfg(test)]
#[path = "makers_tests.rs"]
mod tests;
