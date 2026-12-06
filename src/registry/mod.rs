//! The registry core (EXT-043, ADR-0056 decision 14.2): what lets a part of the app list its
//! sources, engines or views without a closed `enum` that every new one must edit.
//!
//! - [`Key`]: the id of an entry, `<addon-id>/<name>` (`shale/notes`, `mail-extra/inbox`). Both
//!   parts are validated when the key is made, so a key is always safe to store, show and compare.
//! - [`Registry`]: an ordered list of entries by key. Insertion keeps the order (it is the order the
//!   entries are shown in), a key that is registered twice is refused, and an entry is found by key.
//!
//! The built-in entries are registered from inside the binary, under the addon id [`CORE`]; an
//! extension registers under its own id. A feature that wants a registry owns one (a
//! `Registry<Descriptor>` built by its own `builtin()` function) and checks what is specific to it
//! (a prefix letter that must be unique, say) before it calls [`Registry::register`].

use std::collections::HashMap;
use std::fmt;

pub mod live;
pub mod payload;

pub use live::{leak_str, Live};
pub use payload::Payload;

/// The addon id of everything that is built into Shale.
pub const CORE: &str = "shale";

/// The most characters of one part of a key.
pub const MAX_PART: usize = 48;

/// Why a key or a registration was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// the text is not `<addon-id>/<name>`
    NotAKey(String),
    /// a part of the key is empty, too long or has a character that is not allowed
    BadPart { part: &'static str, text: String, why: &'static str },
    /// an entry with the key is registered already
    Duplicate(Key),
    /// a rule of the registry's owner was broken (a prefix letter in use, say)
    Refused(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotAKey(t) => write!(f, "“{t}” is not a key; a key is <addon-id>/<name>"),
            Error::BadPart { part, text, why } => write!(f, "the {part} “{text}” {why}"),
            Error::Duplicate(k) => write!(f, "“{k}” is registered already"),
            Error::Refused(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Error {}

/// The id of an entry of a registry: `<addon-id>/<name>`. Each part is 1 to [`MAX_PART`] characters of
/// `a-z`, `0-9`, `-` and `_`, and starts with a letter or digit.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    text: String,
    /// the byte of the `/`
    slash: usize,
}

fn check_part(part: &'static str, text: &str) -> Result<(), Error> {
    let bad = |why| Err(Error::BadPart { part, text: text.chars().take(MAX_PART + 1).collect(), why });
    if text.is_empty() {
        return bad("is empty");
    }
    if text.chars().count() > MAX_PART {
        return bad("is too long");
    }
    if !text.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit()) {
        return bad("starts with something else than a letter or digit");
    }
    if !text.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_') {
        return bad("has a character other than a-z, 0-9, - and _");
    }
    Ok(())
}

impl Key {
    /// The key of `name` in the addon `addon`.
    pub fn new(addon: &str, name: &str) -> Result<Key, Error> {
        check_part("addon id", addon)?;
        check_part("name", name)?;
        Ok(Key { text: format!("{addon}/{name}"), slash: addon.len() })
    }

    /// The key of a built-in entry (`shale/<name>`).
    pub fn core(name: &str) -> Result<Key, Error> {
        Key::new(CORE, name)
    }

    /// The key a text spells.
    pub fn parse(text: &str) -> Result<Key, Error> {
        let (addon, name) = text.split_once('/').ok_or_else(|| Error::NotAKey(text.chars().take(MAX_PART * 2 + 2).collect()))?;
        Key::new(addon, name)
    }

    pub fn addon(&self) -> &str {
        &self.text[..self.slash]
    }

    pub fn name(&self) -> &str {
        &self.text[self.slash + 1..]
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Is the entry built into Shale?
    pub fn is_core(&self) -> bool {
        self.addon() == CORE
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key({})", self.text)
    }
}

impl std::str::FromStr for Key {
    type Err = Error;

    fn from_str(s: &str) -> Result<Key, Error> {
        Key::parse(s)
    }
}

/// A key is stored as its text and read back with the checks of [`Key::parse`].
impl serde::Serialize for Key {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.text)
    }
}

impl<'de> serde::Deserialize<'de> for Key {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Key, D::Error> {
        let text = String::deserialize(d)?;
        Key::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// An ordered list of entries, each under a [`Key`].
#[derive(Debug, Clone)]
pub struct Registry<T> {
    entries: Vec<(Key, T)>,
    /// the place of each key in `entries`, so that a lookup does not walk the list (EXT-050)
    places: HashMap<Key, usize>,
}

impl<T> Default for Registry<T> {
    fn default() -> Self {
        Registry { entries: Vec::new(), places: HashMap::new() }
    }
}

impl<T> Registry<T> {
    pub fn new() -> Registry<T> {
        Registry::default()
    }

    /// Add an entry after the ones there; a key that is there already is refused and nothing changes.
    /// Returns the position of the entry.
    pub fn register(&mut self, key: Key, value: T) -> Result<usize, Error> {
        if self.contains(&key) {
            return Err(Error::Duplicate(key));
        }
        self.places.insert(key.clone(), self.entries.len());
        self.entries.push((key, value));
        Ok(self.entries.len() - 1)
    }

    /// The position of an entry, which is its place in the order.
    pub fn position(&self, key: &Key) -> Option<usize> {
        self.places.get(key).copied()
    }

    /// The entry at a position of the order.
    pub fn at(&self, index: usize) -> Option<(&Key, &T)> {
        self.entries.get(index).map(|(k, v)| (k, v))
    }

    pub fn contains(&self, key: &Key) -> bool {
        self.position(key).is_some()
    }

    /// The entries in the order they were registered.
    pub fn iter(&self) -> impl Iterator<Item = (&Key, &T)> {
        self.entries.iter().map(|(k, v)| (k, v))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// The entries in the order they were registered, taken out of the registry (what a [`Live`] starts from).
    pub fn into_entries(self) -> Vec<(Key, T)> {
        self.entries
    }
}

#[cfg(test)]
mod tests;
