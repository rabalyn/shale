//! The one computer that syncs an add-on in a vault (EXT-105, ZAM-044): the name of the computer, for each add-on, in the file
//! `<vault>/.shale/addon-sync.json`, which travels with the vault so a second computer finds it and does not sync too. The scheduler
//! runs an add-on's accounts only on the computer named here; the first account of an add-on in a vault makes this computer the one,
//! and "Sync on this computer" changes it.
//!
//! This is the host's own store until `vault/state` serves the add-on's per-vault keys (EXT-103): then the name moves to
//! `addons.<id>` of the vault's settings, and only [`load`] and [`claim`] change.

use crate::fsutil;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// The file in the vault's `.shale` folder.
pub const FILE: &str = "addon-sync.json";

/// The computers of the add-ons of a vault, by add-on id.
pub type Devices = BTreeMap<String, String>;

fn path(root: &Path) -> PathBuf {
    root.join(".shale").join(FILE)
}

/// The computers named in the vault at `root`; none when the file is not there or is not what this reads (it is then written
/// again by the next claim).
pub fn load(root: &Path) -> Devices {
    std::fs::read(path(root)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Whether `me` is the computer that syncs `addon` according to `devices`.
pub fn is_here(devices: &Devices, addon: &str, me: &str) -> bool {
    !me.is_empty() && devices.get(addon).is_some_and(|d| d == me)
}

/// Makes `me` the computer that syncs `addon` in the vault at `root`; the new list.
pub fn claim(root: &Path, addon: &str, me: &str) -> io::Result<Devices> {
    let mut devices = load(root);
    devices.insert(addon.to_string(), me.to_string());
    std::fs::create_dir_all(root.join(".shale"))?;
    let mut text = serde_json::to_string_pretty(&devices).map_err(io::Error::other)?;
    text.push('\n');
    fsutil::write_atomic_in(root, &path(root), text.as_bytes())?;
    Ok(devices)
}

#[cfg(test)]
#[path = "device_tests.rs"]
mod tests;
