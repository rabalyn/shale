//! A manifest's `settings_schema` as a settings section (EXT-089, EXT-048): a JSON schema that is an object with
//! `properties`, each property one field of the section.
//!
//! | property | field |
//! |---|---|
//! | `"type": "boolean"` | a switch |
//! | `"type": "integer"` with `minimum` and `maximum` | a whole number in the range |
//! | `"type": "string"` | a text |
//! | `"type": "string"` with `"enum": [words]` | one word of the list |
//! | `"type": "array"` of flat objects | a list of rows, up to 20 (EXT-152, [`super::rows`]) |
//!
//! An optional `order` at the top level lists property names: those come first, in that order, and the other
//! properties follow by name (a JSON map has no order of its own); a name that is not a property is refused.
//!
//! Every property needs a `description` and a `default` that fits; `title` is the label. A schema that says more
//! than a field can hold (another type, a pattern, a length, a property without a range, an unknown word of the
//! schema) is refused with the reason, and the add-on then has no section: its table in the settings file is kept
//! as it was read.

use super::rows::{Rows, ARRAY_WORDS};
use super::{Field, Kind, Section};
use serde_json::{Map, Value};

/// The words of a schema that a section understands, besides the ones of each kind.
const COMMON: [&str; 5] = ["type", "title", "description", "default", "$comment"];

fn only(map: &Map<String, Value>, allowed: &[&str], what: &str) -> Result<(), String> {
    match map.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(k) => Err(format!("{what} uses \"{k}\", which a settings field cannot express")),
        None => Ok(()),
    }
}

fn text<'a>(map: &'a Map<String, Value>, key: &str, what: &str) -> Result<&'a str, String> {
    match map.get(key) {
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.as_str()),
        Some(_) => Err(format!("{what} has a \"{key}\" that is not text or is empty")),
        None => Err(format!("{what} has no \"{key}\"")),
    }
}

fn whole(map: &Map<String, Value>, key: &str, what: &str) -> Result<i64, String> {
    map.get(key).and_then(Value::as_i64).ok_or_else(|| format!("{what} needs a whole number \"{key}\""))
}

pub(super) fn field(name: &str, prop: &Value) -> Result<Field, String> {
    let what = format!("the property {name}");
    let map = prop.as_object().ok_or_else(|| format!("{what} is not an object"))?;
    let description = text(map, "description", &what)?.to_string();
    let label = match map.get("title") {
        None => String::new(),
        Some(_) => text(map, "title", &what)?.to_string(),
    };
    let default = map.get("default").cloned().ok_or_else(|| format!("{what} has no \"default\""))?;
    let kind = match map.get("type").and_then(Value::as_str) {
        Some("boolean") => {
            only(map, &COMMON, &what)?;
            Kind::Bool
        }
        Some("integer") => {
            only(map, &[&COMMON[..], &["minimum", "maximum"]].concat(), &what)?;
            Kind::Int { min: whole(map, "minimum", &what)?, max: whole(map, "maximum", &what)? }
        }
        Some("string") => {
            only(map, &[&COMMON[..], &["enum"]].concat(), &what)?;
            match map.get("enum") {
                None => Kind::Text,
                Some(Value::Array(words)) => {
                    let words: Option<Vec<String>> = words.iter().map(|w| w.as_str().map(String::from)).collect();
                    Kind::Choice(words.ok_or_else(|| format!("{what} has an \"enum\" with something that is not a word"))?)
                }
                Some(_) => return Err(format!("{what} has an \"enum\" that is not a list")),
            }
        }
        Some("array") => {
            only(map, &[&COMMON[..], &ARRAY_WORDS[..]].concat(), &what)?;
            Kind::Rows(Rows::from_prop(name, map)?)
        }
        Some(other) => return Err(format!("{what} has the type \"{other}\"; a settings field is boolean, integer, string or a list of rows")),
        None => return Err(format!("{what} has no \"type\"")),
    };
    Ok(Field { name: name.to_string(), label, kind, default, description })
}

/// The section of add-on `addon` that `schema` describes, or why it cannot be one.
pub fn section_of(addon: &str, schema: &Value) -> Result<Section, String> {
    let root = schema.as_object().ok_or("the settings schema is not an object")?;
    only(root, &["$schema", "type", "title", "description", "properties", "order", "additionalProperties", "$comment"], "the settings schema")?;
    if root.get("type").is_some_and(|t| t != "object") {
        return Err("the settings schema is not of the type \"object\"".to_string());
    }
    let props = root.get("properties").and_then(Value::as_object).filter(|p| !p.is_empty()).ok_or("the settings schema has no \"properties\"")?;
    let mut fields = props.iter().map(|(name, prop)| field(name, prop)).collect::<Result<Vec<_>, _>>()?;
    if let Some(order) = root.get("order") {
        let not_names = "the \"order\" of the settings schema is not a list of names";
        let list = order.as_array().ok_or(not_names)?;
        let names = list.iter().map(|n| n.as_str().ok_or(not_names)).collect::<Result<Vec<&str>, _>>()?;
        if let Some(bad) = names.iter().find(|n| !props.contains_key(**n)) {
            return Err(format!("the \"order\" of the settings schema names {bad}, which is not a property"));
        }
        // (a stable sort: the rest keeps its order by name)
        fields.sort_by_key(|f| names.iter().position(|n| *n == f.name).unwrap_or(names.len()));
    }
    let description = match root.get("description") {
        Some(Value::String(d)) if !d.trim().is_empty() => d.clone(),
        _ => format!("The settings of the {} add-on.", addon),
    };
    Section::new(addon, &description, fields).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests;
