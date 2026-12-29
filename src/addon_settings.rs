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
//! Shale itself registers no section (its settings are typed fields of `Config`); the add-on state
//! of the window (`extension::app`) registers the section of each installed add-on whose manifest
//! has a `settings_schema`, converted by [`schema::section_of`] (EXT-089), and publishes the
//! registry ([`publish`]) so that the settings file is written with it. A schema that cannot be
//! expressed is refused with the reason and the add-on has no section; its table is kept as it was.

use crate::registry::{Error, Key, Registry};
use serde_json::{Map, Value};
use std::sync::{Arc, Mutex};

pub mod rows;
pub mod schema;

/// The name of add-on `id` as the page shows it: the id with a capital letter and spaces (`git-sync` is "Git sync").
pub fn name_of(id: &str) -> String {
    let spaced = id.replace(['-', '_'], " ");
    let mut chars = spaced.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// The longest name an add-on writes itself with in a title or a button.
const MAX_WRITTEN_NAME: usize = 40;

/// The name add-on `id` writes itself with in titles and buttons (EXT-232): the `name` of its manifest, which is text from outside
/// (one line, no invisible or control character, at most 40 characters), else [`name_of`]. Not for a place that asks for a
/// permission or an account: an add-on can give itself the name of another.
pub fn written_name(manifest_name: Option<&str>, id: &str) -> String {
    let mut name: String = crate::remote_text::plain_name(manifest_name.unwrap_or_default()).chars().take(MAX_WRITTEN_NAME).collect();
    name.truncate(name.trim_end().len());
    if name.is_empty() {
        name_of(id)
    } else {
        name
    }
}

/// The name in the texts of an add-on's page (EXT-232): the `name` of its manifest, else the one made from the id. Never the name of a folder.
pub fn shown_name(manifest_name: Option<&str>, id: &str) -> String {
    manifest_name.map(str::trim).filter(|n| !n.is_empty()).map_or_else(|| name_of(id), str::to_string)
}

/// The name the pages show for add-on `id`: the `name` of its manifest, else the id as written (the importers' list and Settings → Add-ons).
pub fn addon_name(manifest_name: Option<&str>, id: &str) -> String {
    manifest_name.map(str::trim).filter(|n| !n.is_empty()).unwrap_or(id).to_string()
}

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
    /// a list of rows of flat fields (EXT-152)
    Rows(rows::Rows),
}

/// One setting of a section.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// 1 to 48 characters of `a-z`, `0-9`, `-` and `_`, starting with a letter or digit
    pub name: String,
    /// What the Settings tab and its search call the field; empty: the name with spaces and a capital letter
    pub label: String,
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
            (Kind::Rows(rows), Value::Array(_)) => rows.fix(v, &self.default),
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
    pub fn new(addon: &str, description: &str, mut fields: Vec<Field>) -> Result<Section, Error> {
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
                (Kind::Rows(rows), list @ Value::Array(_)) => rows.fits(list),
                _ => false,
            };
            if !fits || f.fix(Some(&f.default)) != f.default {
                return bad("has a default that does not fit it");
            }
        }
        for f in &mut fields {
            if f.label.is_empty() {
                f.label = name_of(&f.name);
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

static LIVE: Mutex<Option<Arc<Registry<Section>>>> = Mutex::new(None);

/// The registered sections: none are built in, the add-on state of the window publishes the ones of the installed add-ons.
pub fn sections() -> Arc<Registry<Section>> {
    #[cfg(test)]
    if let Some(mine) = HERE.with(|here| here.borrow().clone()) {
        return mine;
    }
    // (the registry of nothing is one, the same for every call, so a caller can tell that nothing was published in between)
    static NONE: std::sync::OnceLock<Arc<Registry<Section>>> = std::sync::OnceLock::new();
    LIVE.lock().ok().and_then(|g| g.clone()).unwrap_or_else(|| Arc::clone(NONE.get_or_init(Arc::default)))
}

#[cfg(test)]
thread_local!(static HERE: std::cell::RefCell<Option<Arc<Registry<Section>>>> = const { std::cell::RefCell::new(None) });

/// The sections of [`publish_in_this_test`], until this is dropped.
#[cfg(test)]
pub(crate) struct Published;

#[cfg(test)]
impl Drop for Published {
    fn drop(&mut self) {
        HERE.with(|here| *here.borrow_mut() = None);
    }
}

/// `reg` as the registered sections for this test's thread only, as the window publishes them.
#[cfg(test)]
pub(crate) fn publish_in_this_test(reg: Registry<Section>) -> Published {
    HERE.with(|here| *here.borrow_mut() = Some(Arc::new(reg)));
    Published
}

/// Make `reg` the registered sections: what the settings file is written with from now on.
pub fn publish(reg: Registry<Section>) {
    if let Ok(mut live) = LIVE.lock() {
        *live = Some(Arc::new(reg));
    }
}

/// The fields every account of an extension has (EXT-104) and what the settings file says of each.
const ACCOUNT_FIELDS: [(&str, &str); 6] = [
    ("id", "What names the account to the extension and in the keyring; made by Shale, never changed."),
    ("name", "The name of the account, as Settings > Add-ons shows it."),
    ("url", "The address of the account's own server; the credential is sent only there."),
    ("folder", "The folder of the extension's notes below the addons folder; empty: the extension's own."),
    ("sync_on_start", "Sync this account when Shale starts (true) or not (false)."),
    ("sync_hours", "Hours between two syncs of this account; 0: no regular sync."),
];

/// What the settings file says about the setting at `path` (`addons`, `addons.<id>` or
/// `addons.<id>.<field>`); none for a section or field that is not registered.
pub fn describe<'a>(reg: &'a Registry<Section>, path: &[String]) -> Option<&'a str> {
    match path {
        [a] if a == "addons" => Some("The settings of extensions, one table [addons.<id>] for each extension. The table of an extension that is not installed is kept as it is."),
        [a, _, acc] if a == "addons" && acc == "accounts" => Some("The accounts of the extension, one [[addons.<id>.accounts]] table each: the host's fields and the fields the extension's manifest asks for. Settings > Add-ons has the form. A secret is never written here, the keyring holds it."),
        [a, _, acc, field] if a == "addons" && acc == "accounts" && ACCOUNT_FIELDS.iter().any(|(f, _)| *f == field.as_str()) => ACCOUNT_FIELDS.iter().find(|(f, _)| *f == field.as_str()).map(|(_, d)| *d),
        [a, _, acc, ..] if a == "addons" && acc == "accounts" => Some("A field of the account that the extension's manifest declares, or a list of its records; Settings > Add-ons draws it."),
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
