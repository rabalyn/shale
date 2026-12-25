//! Custom fields of NetBox (NBX-019, NBX-020): the names the account gives, and what the value of a field in a row says.

use crate::clean;
use crate::kinds::named;
use serde_json::Value;
use shale_source_protocol::MAX_LINK_FIELD_TEXT;

/// The most custom fields an account searches.
pub const MAX_FIELDS: usize = 5;
/// The longest name of a custom field.
const MAX_NAME: usize = 50;

/// The custom fields an account names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Named {
    /// Names a search asks, at most [`MAX_FIELDS`], each once, in the order written.
    pub names: Vec<String>,
    /// Entries that are no field name, as written (cut short), for "Check the account".
    pub wrong: Vec<String>,
    /// Names beyond [`MAX_FIELDS`].
    pub left_out: Vec<String>,
}

/// Whether `name` is one NetBox gives a custom field: letters, digits and `_`, but no `__`, which begins a look-up of a filter.
fn is_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME && !name.contains("__") && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl Named {
    /// The value of the form's list: rows with a `name`.
    pub fn read(value: Option<&Value>) -> Named {
        let mut all = Named::default();
        for row in value.and_then(Value::as_array).into_iter().flatten() {
            let name = row["name"].as_str().or_else(|| row.as_str()).unwrap_or_default().trim();
            if name.is_empty() || all.names.iter().chain(&all.left_out).any(|n| n == name) {
                continue;
            }
            if !is_name(name) {
                all.wrong.push(clean::line(name, MAX_NAME));
            } else if all.names.len() < MAX_FIELDS {
                all.names.push(name.to_string());
            } else {
                all.left_out.push(name.to_string());
            }
        }
        all
    }
}

/// The label of a field: that of its definition, else its name with `_` as a space and a capital first letter.
pub fn label(name: &str, defined: Option<&str>) -> String {
    let said = clean::line(defined.unwrap_or_default(), MAX_NAME);
    if !said.is_empty() {
        return said;
    }
    let spaced = name.replace('_', " ");
    let mut chars = spaced.trim().chars();
    chars.next().map_or_else(|| name.to_string(), |first| first.to_uppercase().chain(chars).collect())
}

/// The value and label of a choice as a row gives it.
fn choice(value: &Value) -> Option<(&Value, &str)> {
    let map = value.as_object().filter(|map| map.len() == 2)?;
    Some((map.get("value")?, map.get("label")?.as_str()?))
}

/// An object of NetBox as a row nests it.
fn nested(value: &Value) -> bool {
    value["id"].is_u64() && (value["display"].is_string() || value["url"].is_string())
}

/// One value that is no list, as a person reads it; None for one that is not shown (nested or JSON).
fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(yes) => Some(if *yes { "yes" } else { "no" }.to_string()),
        Value::Object(_) if nested(value) => Some(named(value)),
        Value::Object(_) => choice(value).map(|(_, label)| label.to_string()),
        Value::Null | Value::Array(_) => None,
    }
}

/// The value of a custom field as the card shows it: empty when there is none or it is not shown.
pub fn shown(value: &Value) -> String {
    let text = match value {
        Value::Array(items) => items.iter().map(scalar).collect::<Option<Vec<_>>>().map(|all| all.join(", ")),
        one => scalar(one),
    };
    clean::line(&text.unwrap_or_default(), MAX_LINK_FIELD_TEXT)
}

/// The texts of a value that a word is compared with: what is shown, and of a choice its stored value too.
pub fn texts(value: &Value) -> Vec<String> {
    let items = match value {
        Value::Array(items) => items.iter().collect(),
        one => vec![one],
    };
    let mut all = Vec::new();
    for item in items {
        all.extend(scalar(item));
        all.extend(choice(item).and_then(|(stored, _)| scalar(stored)));
    }
    all
}
