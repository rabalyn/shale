//! The typed settings of an extension (EXT-048, ADR-0056 decision 14.2): each extension has one
//! section `[addons.<id>]` of the settings file, registered through the registry core (EXT-043)
//! under the key `<id>/settings` with the fields it has (a switch, a number in a range, a text, a
//! choice), each with a default and a description.
//!
//! The file keeps every section as it was read (`Config::addons`), so what a registry does not know
//! is not lost: the table of an extension that is not installed, a field that a newer version of an
//! extension added and a value of the wrong kind in a section nobody registered are all written back
//! unchanged. Only a registered section is looked at, when the file is written ([`normalize`]): a
//! missing field gets its default, a value of the wrong kind falls back to it and a number outside
//! its range is moved to the nearest end, the same leniency every other setting has (CFG-004), and
//! every field is described in the file like the settings of the core (CFG-009).
//!
//! Shale itself registers no section (its settings are typed fields of `Config`); an extension
//! host registers the sections of the extensions it runs. Nothing starts an extension yet
//! (EXT-001), so this whole module is built by the tests only (`main.rs`), and the app writes the
//! tables of `addons` as it read them, without a section. When a host runs, the module becomes part
//! of the app and the manifest's `settings_schema` is turned into a section there.

use crate::registry::{Error, Key, Registry};
use serde_json::{Map, Value};
use std::sync::OnceLock;

/// What a field holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Bool,
    /// a whole number from `min` to `max`
    Int {
        min: i64,
        max: i64,
    },
    Text,
    /// one of these words
    Choice(Vec<String>),
}

/// One setting of a section.
#[derive(Clone, Debug)]
pub struct Field {
    /// 1 to 48 characters of `a-z`, `0-9`, `-` and `_`, starting with a letter or digit
    pub name: String,
    pub kind: Kind,
    pub default: Value,
    /// what the comment above the setting in the file says
    pub description: String,
}

impl Field {
    /// The value to use for what the file holds: the value itself when it fits the kind, a number
    /// outside the range moved into it, else the default.
    pub fn fix(&self, stored: Option<&Value>) -> Value {
        let Some(v) = stored else { return self.default.clone() };
        match (&self.kind, v) {
            (Kind::Bool, Value::Bool(_)) | (Kind::Text, Value::String(_)) => v.clone(),
            (Kind::Int { min, max }, Value::Number(n)) => n.as_i64().map(|i| Value::from(i.clamp(*min, *max))).unwrap_or_else(|| self.default.clone()),
            (Kind::Choice(words), Value::String(s)) if words.contains(s) => v.clone(),
            _ => self.default.clone(),
        }
    }
}

/// The settings section of one extension: `[addons.<id>]`.
#[derive(Clone, Debug)]
pub struct Section {
    /// `<id>/settings`
    pub key: Key,
    pub description: String,
    pub fields: Vec<Field>,
}

impl Section {
    /// A section of the addon `addon`; a field name that is not valid or is there twice, a default that
    /// does not fit its kind, a range that is empty, a choice without words or a missing description is refused.
    pub fn new(addon: &str, description: &str, fields: Vec<Field>) -> Result<Section, Error> {
        let key = Key::new(addon, "settings")?;
        if description.is_empty() || fields.is_empty() {
            return Err(Error::Refused(format!("{key} needs a description and a field.")));
        }
        for (i, f) in fields.iter().enumerate() {
            Key::new(addon, &f.name)?;
            let bad = |why: &str| Err(Error::Refused(format!("the field {} of {key} {why}.", f.name)));
            if f.description.is_empty() {
                return bad("has no description");
            }
            if fields[..i].iter().any(|o| o.name == f.name) {
                return bad("is there twice");
            }
            match &f.kind {
                Kind::Int { min, max } if min > max => return bad("has an empty range"),
                Kind::Choice(words) if words.is_empty() => return bad("has no choice"),
                _ => {}
            }
            let fits = match (&f.kind, &f.default) {
                (Kind::Bool, Value::Bool(_)) | (Kind::Text, Value::String(_)) => true,
                (Kind::Int { .. }, Value::Number(n)) => n.as_i64().is_some(),
                (Kind::Choice(words), Value::String(s)) => words.contains(s),
                _ => false,
            };
            if !fits || f.fix(Some(&f.default)) != f.default {
                return bad("has a default that does not fit it");
            }
        }
        Ok(Section { key, description: description.to_string(), fields })
    }
}

/// Add a section to a registry; one of an addon that has a section already is refused.
pub fn register(reg: &mut Registry<Section>, section: Section) -> Result<(), Error> {
    let key = section.key.clone();
    reg.register(key, section)?;
    Ok(())
}

/// The registered sections: none are built in.
pub fn sections() -> &'static Registry<Section> {
    static SECTIONS: OnceLock<Registry<Section>> = OnceLock::new();
    SECTIONS.get_or_init(Registry::new)
}

/// What the settings file says about the setting at `path` (`addons`, `addons.<id>` or
/// `addons.<id>.<field>`); none for a section or field that is not registered.
pub fn describe<'a>(reg: &'a Registry<Section>, path: &[String]) -> Option<&'a str> {
    match path {
        [a] if a == "addons" => Some("The settings of extensions, one table [addons.<id>] for each extension. The table of an extension that is not installed is kept as it is."),
        [a, id] if a == "addons" => section_of(reg, id).map(|s| s.description.as_str()),
        [a, id, field] if a == "addons" => section_of(reg, id)?.fields.iter().find(|f| f.name == *field).map(|f| f.description.as_str()),
        _ => None,
    }
}

/// Where the setting at `path` stands among the registered ones (the order of registration and of the fields).
pub fn rank(reg: &Registry<Section>, path: &[String]) -> Option<usize> {
    match path {
        [a, id] if a == "addons" => reg.iter().position(|(k, _)| k.addon() == id),
        [a, id, field] if a == "addons" => section_of(reg, id)?.fields.iter().position(|f| f.name == *field),
        _ => None,
    }
}

fn section_of<'a>(reg: &'a Registry<Section>, id: &str) -> Option<&'a Section> {
    let key = Key::new(id, "settings").ok()?;
    reg.iter().find(|(k, _)| **k == key).map(|(_, s)| s)
}

/// Make every registered section of `addons` (the table `addons` of the file) whole: a table that is
/// missing, or is not a table, becomes the defaults; a field is fixed ([`Field::fix`]). Everything
/// else, the fields a section does not know and the sections nobody registered, stays as it is.
pub fn normalize(reg: &Registry<Section>, addons: &mut Map<String, Value>) {
    for (key, section) in reg.iter() {
        let table = addons.entry(key.addon().to_string()).or_insert_with(|| Value::Object(Map::new()));
        if !table.is_object() {
            *table = Value::Object(Map::new());
        }
        if let Value::Object(fields) = table {
            for f in &section.fields {
                let fixed = f.fix(fields.get(&f.name));
                fields.insert(f.name.clone(), fixed);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
