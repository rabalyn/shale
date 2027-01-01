//! What the shape panel keeps per person (SHAPE-022): open and width, the folds, the switched-off libraries, the favourites and the
//! shapes used last. It is a file of this device in the data folder, so the sync of a vault never carries it (SYNC-230), and no set
//! and no drawing holds any of it. What is read is limited; a broken entry is dropped and the rest is kept.

use crate::shapes::{Origin, Shape};
use crate::vault_state::Versioned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::path::PathBuf;

/// How many shapes used last are kept.
pub const RECENT: usize = 20;
/// The most entries of the other lists, and the longest entry.
const ENTRIES: usize = 2000;
const ENTRY: usize = 600;
pub const WIDTH: std::ops::RangeInclusive<f32> = 220.0..=600.0;
const DEFAULT_WIDTH: f32 = 300.0;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Person {
    pub version: u64,
    #[serde(deserialize_with = "flag")]
    pub open: bool,
    #[serde(deserialize_with = "width")]
    pub width: f32,
    /// the headings that are not as they are by default
    #[serde(deserialize_with = "texts")]
    pub folds: Vec<String>,
    /// the libraries switched off
    #[serde(deserialize_with = "texts")]
    pub off: Vec<String>,
    /// shape keys, in the order they were starred
    #[serde(deserialize_with = "texts")]
    pub favourites: Vec<String>,
    /// shape keys, the last used first
    #[serde(deserialize_with = "texts")]
    pub recent: Vec<String>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for Person {
    fn default() -> Self {
        Person { version: Self::CURRENT, open: false, width: DEFAULT_WIDTH, folds: vec![], off: vec![], favourites: vec![], recent: vec![], other: Map::new() }
    }
}

impl Versioned for Person {
    const CURRENT: u64 = 1;
    const WHAT: &'static str = "shape panel state";
    fn step(_: &mut Map<String, Value>, _: u64) {}
}

fn flag<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(Value::deserialize(d)?.as_bool().unwrap_or(false))
}

fn width<'de, D: Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    let w = Value::deserialize(d)?.as_f64().map_or(DEFAULT_WIDTH, |w| w as f32);
    Ok(w.clamp(*WIDTH.start(), *WIDTH.end()))
}

/// The texts of a list that can be used: no other values, nothing overlong, no control characters, each once.
fn texts<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let value = Value::deserialize(d)?;
    let mut seen = std::collections::HashSet::new();
    let all = value.as_array().map(Vec::as_slice).unwrap_or_default();
    let good = all.iter().filter_map(Value::as_str).filter(|t| !t.is_empty() && t.len() <= ENTRY && !t.contains(char::is_control));
    Ok(good.filter(|t| seen.insert(*t)).take(ENTRIES).map(str::to_string).collect())
}

/// Where the state is kept on this device.
pub fn state_path() -> Option<PathBuf> {
    crate::userdirs::data_dir().map(|d| d.join("shale").join("shape-panel.json"))
}

/// Where a set comes from, as kept: `vault` or `addon:<id>`.
pub fn origin_key(origin: &Origin) -> String {
    match origin {
        Origin::Vault => "vault".into(),
        Origin::Addon(id) => format!("addon:{id}"),
    }
}

/// The key of a shape: where its set comes from and its id, which begins with the set's id.
pub fn shape_key(origin: &Origin, shape: &Shape) -> String {
    format!("{}|{}", origin_key(origin), shape.id)
}

/// The key of a shape, taken apart.
pub fn parse_key(key: &str) -> Option<(Origin, &str)> {
    let (origin, id) = key.split_once('|')?;
    let origin = match origin.strip_prefix("addon:") {
        Some(addon) => Origin::Addon(addon.to_string()),
        None if origin == "vault" => Origin::Vault,
        None => return None,
    };
    Some((origin, id))
}

/// Puts `key` in front of the shapes used last.
pub fn used(recent: &mut Vec<String>, key: String) {
    recent.retain(|k| *k != key);
    recent.insert(0, key);
    recent.truncate(RECENT);
}

/// Adds `entry` to the list, or takes it out when it is in it.
pub fn toggle(list: &mut Vec<String>, entry: &str) {
    match list.iter().position(|e| e == entry) {
        Some(at) => {
            list.remove(at);
        }
        None => list.push(entry.to_string()),
    }
}
