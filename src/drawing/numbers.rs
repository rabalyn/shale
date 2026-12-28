//! A drawing whose number fields hold what is no number (a text, `null`) still opens, and writes it back as it was (DRAW-047). Such
//! a value stands aside in `Element::unread` while the field holds a stand-in; for a place the stand-in is out of the canvas's
//! reach, so the element is not shown and nothing moves it. An element whose numbers are all numbers takes the plain way.
//! (A child module of `drawing`.)

use super::Element;
use serde::{de::Error as _, ser::Error as _, Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{json, Map, Value};

/// The stand-in for a place that is no number.
const NOWHERE: f64 = f64::MAX;

/// What the field `key` holds while `value`, which stands in the file, cannot be read; `None` when it can.
fn stand_in(key: &str, value: &Value) -> Option<Value> {
    let number = |v: &Value| v.is_number();
    match key {
        "x" | "y" | "width" | "height" => (!number(value)).then(|| json!(NOWHERE)),
        "angle" => (!number(value)).then(|| json!(0.0)),
        "strokeWidth" | "roughness" => (!number(value)).then(|| json!(1.0)),
        "opacity" => (!number(value)).then(|| json!(100.0)),
        "fontSize" => (!number(value) && !value.is_null()).then_some(Value::Null),
        "seed" | "version" | "versionNonce" => value.as_u64().is_none().then(|| json!(0)),
        "points" => {
            let pair = |p: &Value| p.as_array().is_some_and(|p| p.len() == 2 && p.iter().all(number));
            (!value.as_array().is_some_and(|a| a.iter().all(pair))).then(|| json!([[NOWHERE, NOWHERE]]))
        }
        _ => None,
    }
}

impl<'de> Deserialize<'de> for Element {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Element, D::Error> {
        let mut value = Value::deserialize(from)?;
        let mut unread = Map::new();
        if let Value::Object(fields) = &mut value {
            for (key, held) in fields.iter_mut() {
                if let Some(put) = stand_in(key, held) {
                    unread.insert(key.clone(), std::mem::replace(held, put));
                }
            }
        }
        // the derived reader (`remote = "Self"`)
        let mut element = Element::deserialize(value).map_err(D::Error::custom)?;
        element.unread = unread;
        Ok(element)
    }
}

impl Serialize for Element {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        if self.unread.is_empty() {
            return Element::serialize(self, to);
        }
        let mut value = Element::serialize(self, serde_json::value::Serializer).map_err(S::Error::custom)?;
        if let Value::Object(fields) = &mut value {
            for (key, was) in &self.unread {
                // only while the field still holds the stand-in: what was set since is kept
                let now = fields.get(key).cloned().unwrap_or(Value::Null);
                if stand_in(key, was).is_some_and(|put| put == now) {
                    fields.insert(key.clone(), was.clone());
                }
            }
        }
        value.serialize(to)
    }
}
