//! A settings property that is a list of rows (EXT-152, #1198): `"type": "array"` with `"items": {"type": "object", "properties": {…}}`. Each row
//! is one object of flat fields of the four kinds of [`super::Kind`] (a switch, a whole number in a range, a text, one word of a list), each with a
//! description and a default. No row holds a list, an object or a secret. `maxItems` is needed (at most [`MAX_ROWS`]), `minItems` is optional, the
//! default is a list that fits. `"x-unique": "<field>"` makes the host refuse two rows with the same value of that field; a text field with
//! `"format": "vault-folder"` is a folder of the vault, and with `"x-disjoint": true` no two rows may name the same folder or one inside the other
//! (an empty folder is the whole vault, so it overlaps every other row). A refusal is a message on the row and nothing is saved.
//!
//! The sink's own settings are kept in the vault's settings file (a JSON list of objects); the settings of an add-on in `config.toml`, where the
//! list is an array of tables `[[addons.<id>.<field>]]`.

use super::schema::field;
use super::Field;
use serde_json::{Map, Value};

/// The most rows a list may have.
pub const MAX_ROWS: usize = 20;

/// The words of a list property besides the common ones.
pub(super) const ARRAY_WORDS: [&str; 4] = ["items", "minItems", "maxItems", "x-unique"];

/// What a list of rows is made of.
#[derive(Clone, Debug, PartialEq)]
pub struct Rows {
    /// The fields of a row, by name.
    pub items: Vec<Field>,
    pub min: usize,
    pub max: usize,
    /// The field whose value no two rows share.
    pub unique: Option<String>,
    /// The vault-folder field whose folders no two rows share or nest.
    pub disjoint: Option<String>,
    /// The text fields that are a folder of the vault (`"format": "vault-folder"`): the page gives each a **Choose…** button (PICK-015).
    pub folders: Vec<String>,
}

fn count(map: &Map<String, Value>, key: &str, what: &str) -> Result<Option<usize>, String> {
    match map.get(key) {
        None => Ok(None),
        Some(v) => v.as_u64().map(|n| Some(n as usize)).ok_or_else(|| format!("{what} needs a whole number \"{key}\"")),
    }
}

/// The folder as names that are compared: `/` or `\` between, no empty part, case ignored the way the vault's names are.
fn folder_parts(folder: &str) -> Vec<String> {
    folder.split(['/', '\\']).filter(|p| !p.trim().is_empty() && *p != ".").map(|p| crate::vault::name_key(p.trim())).collect()
}

impl Rows {
    /// The rows that the schema property `prop` (named `name`) describes, or why it cannot be a list of rows.
    pub fn from_prop(name: &str, prop: &Map<String, Value>) -> Result<Rows, String> {
        let what = format!("the list {name}");
        let items = prop.get("items").and_then(Value::as_object).ok_or_else(|| format!("{what} has no \"items\" object"))?;
        if items.keys().any(|k| !["type", "properties", "description", "title"].contains(&k.as_str())) || items.get("type").and_then(Value::as_str) != Some("object") {
            return Err(format!("{what} has \"items\" that are not plain objects of \"properties\""));
        }
        let props = items.get("properties").and_then(Value::as_object).filter(|p| !p.is_empty()).ok_or_else(|| format!("{what} has items without \"properties\""))?;
        let max = count(prop, "maxItems", &what)?.ok_or_else(|| format!("{what} has no \"maxItems\""))?;
        if max == 0 || max > MAX_ROWS {
            return Err(format!("{what} has a \"maxItems\" of {max}; it is from 1 to {MAX_ROWS}"));
        }
        let min = count(prop, "minItems", &what)?.unwrap_or(0);
        if min > max {
            return Err(format!("{what} has a \"minItems\" above its \"maxItems\""));
        }
        let (mut fields, mut disjoint, mut folders) = (Vec::new(), None, Vec::new());
        for (item, p) in props {
            let item_what = format!("{what}: the property {item}");
            let mut p = p.as_object().cloned().ok_or_else(|| format!("{item_what} is not an object"))?;
            if matches!(p.get("type").and_then(Value::as_str), Some("array" | "object")) {
                return Err(format!("{item_what} is a list or an object; a row holds flat fields only"));
            }
            if p.contains_key("secret") {
                return Err(format!("{item_what} is a secret; a row holds no secret"));
            }
            let folder = match p.remove("format") {
                None => false,
                Some(Value::String(f)) if f == "vault-folder" && p.get("type").and_then(Value::as_str) == Some("string") && !p.contains_key("enum") => true,
                Some(_) => return Err(format!("{item_what} has a \"format\" that is not \"vault-folder\" on a text")),
            };
            if folder {
                folders.push(item.clone());
            }
            match p.remove("x-disjoint") {
                None | Some(Value::Bool(false)) => {}
                Some(Value::Bool(true)) if folder && disjoint.is_none() => disjoint = Some(item.clone()),
                Some(_) => return Err(format!("{item_what} has an \"x-disjoint\" that is not true on the only vault-folder field of the rows")),
            }
            fields.push(field(item, &Value::Object(p))?);
        }
        let unique = match prop.get("x-unique") {
            None => None,
            Some(Value::String(k)) if fields.iter().any(|f| f.name == *k) => Some(k.clone()),
            Some(_) => return Err(format!("{what} has an \"x-unique\" that is not the name of a field of its rows")),
        };
        Ok(Rows { items: fields, min, max, unique, disjoint, folders })
    }

    /// A new row: every field at its default.
    pub fn new_row(&self) -> Value {
        Value::Object(self.items.iter().map(|f| (f.name.clone(), f.default.clone())).collect())
    }

    /// The list to use for what is stored: every row made whole (a field missing or of the wrong kind falls back to its default, a number is moved
    /// into its range, what is not a field of the rows is dropped), the rows after `max` dropped; `default` when that leaves fewer than `min`.
    pub fn fix(&self, stored: &Value, default: &Value) -> Value {
        let Some(list) = stored.as_array() else { return default.clone() };
        let rows: Vec<Value> = list
            .iter()
            .filter_map(Value::as_object)
            .take(self.max)
            .map(|row| Value::Object(self.items.iter().map(|f| (f.name.clone(), f.fix(row.get(&f.name)))).collect()))
            .collect();
        if rows.len() < self.min {
            default.clone()
        } else {
            Value::Array(rows)
        }
    }

    /// Whether `v` is a list that needs no fixing and that the host would not refuse.
    pub fn fits(&self, v: &Value) -> bool {
        self.fix(v, &Value::Null) == *v && v.as_array().is_some_and(|l| self.problems(l).is_empty())
    }

    /// What the host refuses in these rows: a message for the row it is on (0-based), at most one for each row, naming the other row.
    pub fn problems(&self, rows: &[Value]) -> Vec<(usize, String)> {
        let at = |i: usize, name: &str| rows.get(i).and_then(|r| r.get(name)).cloned().unwrap_or(Value::Null);
        let label_of = |name: &str| self.items.iter().find(|f| f.name == name).map(|f| f.label.to_lowercase()).unwrap_or_default();
        let mut out = Vec::new();
        for i in 0..rows.len() {
            let same = self.unique.as_ref().and_then(|u| (0..i).find(|j| at(*j, u) == at(i, u)).map(|j| (u, j)));
            let nested = self.disjoint.as_ref().and_then(|d| {
                let mine = folder_parts(at(i, d).as_str().unwrap_or(""));
                (0..i).find(|j| {
                    let other = folder_parts(at(*j, d).as_str().unwrap_or(""));
                    mine.starts_with(&other) || other.starts_with(&mine)
                })
            });
            if let Some((u, j)) = same {
                out.push((i, format!("Row {} has the same {} as row {}; each row needs its own.", i + 1, label_of(u), j + 1)));
            } else if let Some(j) = nested {
                out.push((i, format!("Row {} and row {} name the same folder or one inside the other; the folders may not overlap.", i + 1, j + 1)));
            }
        }
        out
    }
}
