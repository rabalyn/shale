//! Spaces: texts that are not Shale's own, each under a name with its own language files (LANG-018, LANG-019, #1230).
//! A space is a set of bundles of its own, so a key or a reference inside a message finds only what the files of that
//! space hold. Its files are untrusted text with the limits of a drop-in file of Shale (LANG-004 to LANG-006, the same
//! `load::parse`). Shale's language picks the chain of each space: the chosen language and its base, when Shale speaks
//! them (LANG-022), then the space's English (LANG-020). The values of a text are written here, never by the message
//! (LANG-023 to LANG-027).

use super::{bundle, format_in, load, Bundle, Failed, I18n, Lang, CURRENT, ENGLISH};
use crate::remote_text;
use fluent_bundle::{FluentArgs, FluentResource};
use std::collections::BTreeMap;
use std::rc::Rc;

/// Content inside a sentence is cut to this many characters, the "…" included (LANG-026).
pub const MAX_CONTENT_CHARS: usize = 80;
/// The most files of one space: those of its package and the drop-ins.
const MAX_SPACE_FILES: usize = 128;
/// The most values of one text.
const MAX_VALUES: usize = 16;
/// The most missing texts that are logged once each; a text past this many is not logged.
const MAX_LOGGED: usize = 256;

/// The unit of an amount, a fixed set (LANG-024).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unit {
    None,
    Mg,
    G,
    Kg,
    Ml,
    L,
    Piece,
}

/// A value of a text with its sort (LANG-023). Numbers are decimal text with a point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Count(u64),
    Number(String),
    Amount {
        number: String,
        unit: Unit,
    },
    /// `currency` is three capital letters (ISO 4217).
    Money {
        number: String,
        currency: String,
    },
    /// `YYYY-MM-DD`; no time zone moves it.
    Day(String),
    /// An RFC 3339 moment, shown in the time zone of the computer.
    Time(String),
    Minutes(u32),
    Bytes(u64),
    /// Text from outside (LANG-026).
    Content(String),
    /// A word that picks a branch of the message.
    Choice(String),
    /// A sort this version does not know.
    Unknown,
}

/// The files of one space and the chain of the chosen language.
pub(super) struct Space {
    langs: BTreeMap<String, Rc<FluentResource>>,
    chain: Vec<Bundle>,
}

impl Space {
    pub(super) fn rechain(&mut self, shale: &BTreeMap<String, Lang>, wanted: &[String]) {
        self.chain = space_chain(shale, wanted, &self.langs);
    }
}

/// The bundles of a space for the tags `wanted`: those Shale speaks too, as the space has them, then its English.
fn space_chain(shale: &BTreeMap<String, Lang>, wanted: &[String], files: &BTreeMap<String, Rc<FluentResource>>) -> Vec<Bundle> {
    let spoken = |tag: &str| shale.contains_key(tag) || tag.split_once('-').is_some_and(|(base, _)| shale.contains_key(base));
    let others = wanted.iter().filter(|t| t.as_str() != ENGLISH && spoken(t));
    let mut chain: Vec<Bundle> = others.filter_map(|t| files.get(t.as_str()).and_then(|res| bundle(t, res))).collect();
    chain.extend(files.get(ENGLISH).and_then(|res| bundle(ENGLISH, res)));
    chain
}

/// The messages of one file of a space, or why it is refused.
fn space_file(tag: &str, bytes: &[u8]) -> Result<Rc<FluentResource>, String> {
    if !load::plain_tag(tag) {
        return Err("its name is not a language tag".to_string());
    }
    let res = load::parse(bytes)?;
    bundle(tag, &res).ok_or_else(|| "its name is not a language tag".to_string())?;
    Ok(res)
}

/// Content as it may stand in a sentence: on one line without invisible characters (FRG-012), cut to
/// [`MAX_CONTENT_CHARS`] with "…" (LANG-026). It is only ever a value, so braces and dollar signs do nothing.
pub fn content(text: &str) -> String {
    let plain = remote_text::plain_name(text);
    if plain.chars().count() <= MAX_CONTENT_CHARS {
        return plain;
    }
    let mut cut: String = plain.chars().take(MAX_CONTENT_CHARS - 1).collect();
    cut.push('…');
    cut
}

/// The English texts of the files of a space, without making one (it works for a space that is not there, such as that of a
/// switched-off add-on); a key that no usable English file has gives none. The files are those [`I18n::set_space`] takes,
/// and as there a later file of the same tag replaces an earlier one.
pub fn english_of(files: &[(String, Vec<u8>)]) -> impl Fn(&str) -> Option<String> {
    let usable = files.iter().rev().filter(|(tag, _)| tag.eq_ignore_ascii_case(ENGLISH)).find_map(|(_, bytes)| space_file(ENGLISH, bytes).ok());
    let english = usable.and_then(|res| bundle(ENGLISH, &res));
    move |key: &str| english.as_ref().and_then(|b| format_in(b, key, None))
}

impl I18n {
    /// Makes the space `name` from `files` (language tag, bytes), replacing one of that name; a later file of the same
    /// tag replaces an earlier one. Returns the files that were refused; `Err` when no English file is usable, and then
    /// there is no space of that name.
    pub fn set_space(&mut self, name: &str, files: &[(String, Vec<u8>)]) -> Result<Vec<Failed>, Failed> {
        self.spaces.remove(name);
        let (mut langs, mut failed) = (BTreeMap::new(), Vec::new());
        for (tag, bytes) in files.iter().take(MAX_SPACE_FILES) {
            let tag = tag.to_ascii_lowercase();
            match space_file(&tag, bytes) {
                Ok(res) => {
                    langs.insert(tag, res);
                }
                Err(reason) => failed.push(Failed { file: format!("{}.ftl", content(&tag)), reason }),
            }
        }
        if !langs.contains_key(ENGLISH) {
            let english = format!("{ENGLISH}.ftl");
            let why = failed.into_iter().find(|f| f.file == english);
            return Err(why.unwrap_or_else(|| Failed { file: english, reason: "there is no English file".to_string() }));
        }
        let mut space = Space { langs, chain: Vec::new() };
        space.rechain(&self.langs, &self.wanted);
        self.spaces.insert(name.to_string(), space);
        Ok(failed)
    }

    /// Takes the space `name` away.
    pub fn drop_space(&mut self, name: &str) {
        self.spaces.remove(name);
    }

    /// The text of `key` of the space `name` with its values: in the first file of the chain that has it and can fill it
    /// (LANG-020), else the core's words "Text missing".
    pub fn tr_space(&self, name: &str, key: &str, values: &[(String, Value)]) -> String {
        let Some(space) = self.spaces.get(name) else { return self.text_missing(name, key) };
        let mut args = FluentArgs::new();
        for (value_name, value) in values.iter().take(MAX_VALUES) {
            // a count is the number, to choose the plural by, and `<name>-shown` the text to show (LANG-027)
            if let Value::Count(n) = value {
                args.set(format!("{value_name}-shown"), self.group(&n.to_string()));
                args.set(value_name.clone(), *n);
            } else {
                args.set(value_name.clone(), self.written(value));
            }
        }
        space.chain.iter().find_map(|b| format_in(b, key, Some(&args))).unwrap_or_else(|| self.text_missing(name, key))
    }

    /// Whether the English file of the space `name` has a text for `key` that needs no value.
    #[cfg(test)]
    pub fn in_english(&self, name: &str, key: &str) -> bool {
        self.spaces.get(name).and_then(|s| s.chain.last()).is_some_and(|b| format_in(b, key, None).is_some())
    }

    fn text_missing(&self, name: &str, key: &str) -> String {
        let mut logged = self.logged.borrow_mut();
        if logged.len() < MAX_LOGGED && logged.insert((name.to_string(), content(key))) {
            tracing::warn!("i18n: {name} has no usable text for the key {:?}", content(key));
        }
        self.tr("i18n-text-missing")
    }

    /// A value as the chosen language writes it (LANG-023).
    fn written(&self, value: &Value) -> String {
        match value {
            Value::Count(n) => self.group(&n.to_string()),
            Value::Number(number) => self.decimal(number),
            Value::Amount { number, unit } => self.amount(number, *unit),
            Value::Money { number, currency } => self.money(number, currency),
            Value::Day(day) => self.day(day),
            Value::Time(moment) => self.moment_at(moment, crate::time::local_offset),
            Value::Minutes(minutes) => super::format::minutes(*minutes),
            Value::Bytes(bytes) => self.bytes(*bytes),
            Value::Content(text) | Value::Choice(text) => content(text),
            Value::Unknown => self.tr("addon-common-unknown"),
        }
    }
}

/// [`I18n::set_space`] of this thread.
pub fn set_space(name: &str, files: &[(String, Vec<u8>)]) -> Result<Vec<Failed>, Failed> {
    CURRENT.with_borrow_mut(|i| i.set_space(name, files))
}

/// [`I18n::drop_space`] of this thread.
pub fn drop_space(name: &str) {
    CURRENT.with_borrow_mut(|i| i.drop_space(name));
}

/// [`I18n::tr_space`] in this thread's language.
pub fn tr_space(name: &str, key: &str, values: &[(String, Value)]) -> String {
    CURRENT.with_borrow(|i| i.tr_space(name, key, values))
}
