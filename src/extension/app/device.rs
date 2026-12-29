//! The one computer that syncs an add-on in a vault (EXT-105, EXT-103, ZAM-044): the name of the computer, for each add-on, is the
//! value `sync-device` of the add-on's own table `addons.<id>` in the vault's `.shale/settings.json`, which is what `vault/state`
//! serves (`services/state.rs`), so the vault carries it to a second computer, which finds it and does not sync too. The scheduler
//! runs an add-on's accounts only on the computer named here; the first account of an add-on in a vault makes this computer the one,
//! and "Sync on this computer" changes it.
//!
//! The first version of this store was the file `<vault>/.shale/addon-sync.json`. It is read once: a name it holds that the settings
//! do not is taken into the settings, and the old file is left where it is (nothing is deleted).

use crate::extension::services::state::StateService;
use crate::fsutil;
use crate::vault_state::VaultData;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// The file of the first version of this store, in the vault's `.shale` folder.
pub const FILE: &str = "addon-sync.json";

/// The key in the add-on's table of the vault's state.
pub const KEY: &str = "sync-device";

/// The computers of the add-ons of a vault, by add-on id.
pub type Devices = BTreeMap<String, String>;

fn old_path(root: &Path) -> PathBuf {
    root.join(".shale").join(FILE)
}

/// The names the vault's settings hold: `addons.<id>.sync-device`.
fn in_settings(root: &Path) -> Devices {
    let (data, _) = VaultData::load(root);
    let Some(Value::Object(addons)) = data.settings.other.get("addons") else { return Devices::new() };
    addons.iter().filter_map(|(id, table)| Some((id.clone(), table.get(KEY)?.as_str()?.to_string()))).collect()
}

/// The names the file of the first version holds; none when it is not there or is not what this reads.
fn in_old_file(root: &Path) -> Devices {
    fsutil::read(old_path(root)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// The computers named in the vault at `root`; none when the vault names none. A name that only the old file holds is taken into
/// the settings first (once: the settings win from then on).
pub fn load(root: &Path) -> Devices {
    let mut devices = in_settings(root);
    for (id, me) in in_old_file(root) {
        if !devices.contains_key(&id) && !me.is_empty() {
            // busy: the old file says it all the same, and it is written at a later load
            if claim(root, &id, &me).map_or_else(|e| e.kind() == io::ErrorKind::ResourceBusy, |_| true) {
                devices.insert(id, me);
            }
        }
    }
    devices
}

/// Whether `me` is the computer that syncs `addon` according to `devices`.
pub fn is_here(devices: &Devices, addon: &str, me: &str) -> bool {
    !me.is_empty() && devices.get(addon).is_some_and(|d| d == me)
}

/// Makes `me` the computer that syncs `addon` in the vault at `root`; the new list.
pub fn claim(root: &Path, addon: &str, me: &str) -> io::Result<Devices> {
    // (a link that leaves the vault is never written through, SEC-056)
    fsutil::ensure_no_links(root, &VaultData::settings_path(root))?;
    // tried once, never waited for: the window calls this (SYNC-160)
    let lock = crate::git::TreeLock::for_vault(root);
    let tree = lock.try_hold().ok_or_else(|| io::Error::new(io::ErrorKind::ResourceBusy, "the vault's files are being changed (a sync or a save): nothing was changed, try again in a moment"))?;
    StateService::new(root, addon).set_held(KEY.to_string(), Value::String(me.to_string()), &tree).map_err(|e| io::Error::other(e.message))?;
    let mut devices = in_settings(root);
    devices.insert(addon.to_string(), me.to_string());
    Ok(devices)
}

#[cfg(test)]
#[path = "device_tests.rs"]
mod tests;
