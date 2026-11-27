//! What the focus timer keeps over a restart (FOCUS-006): the preset in the picker and the timer
//! that runs or is paused, with the end of its phase as a wall-clock time. It belongs to this
//! device, not to a vault, and is session-like state that may be lost (ADR-0005): it is
//! `<data folder>/shale/focus-timer.json`, written atomically.

use super::machine::Machine;
use crate::vault_state::{Loaded, Versioned};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Saved {
    pub version: u64,
    /// the name of the preset in the picker
    pub selected: String,
    pub machine: Option<Machine>,
}

impl Saved {
    pub fn new(selected: String, machine: Option<Machine>) -> Saved {
        Saved { version: <Saved as Versioned>::CURRENT, selected, machine }
    }
}

impl Versioned for Saved {
    const CURRENT: u64 = 1;
    const WHAT: &'static str = "focus timer state";
    fn step(_json: &mut Map<String, Value>, from: u64) {
        match from {
            // 0 → 1: the first format
            0 => {}
            _ => unreachable!("no migration from version {from}"),
        }
    }
}

pub fn load(path: &Path) -> Loaded<Saved> {
    crate::vault_state::load::<Saved>(path)
}

pub fn save(path: &Path, saved: &Saved, writable: bool) -> std::io::Result<bool> {
    crate::vault_state::save(path, saved, writable)
}
