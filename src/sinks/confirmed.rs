//! The links the person confirmed as plain text once (XWIKI-181, #1414): the pair of a note and the note it links to. **Device-local and not in the vault**: a file of
//! the app's own data folder, written through `shale-fsio`, one per vault and sink, named from the hash of the vault's canonical path. It is read when the window opens
//! and written only when the push the confirmation was for starts; a lost or damaged file only means that the links are asked about again.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    pairs: Vec<(String, String)>,
}

/// The file of the vault at `vault` for sink `sink` of add-on `addon`, below the data folder `data_root`.
pub fn path_for(data_root: &Path, vault: &Path, addon: &str, sink: &str) -> PathBuf {
    let id = crate::digest::sha256_hex(crate::known_vaults::canonical(vault).to_string_lossy().as_bytes());
    data_root.join("shale").join("sinks").join(addon).join(format!("{sink}-plain-links-{}.json", &id[..16]))
}

/// The confirmed pairs; none when the file is not there or cannot be read.
pub fn load(path: &Path) -> BTreeSet<(String, String)> {
    shale_fsio::read(path).ok().and_then(|b| serde_json::from_slice::<File>(&b).ok()).map(|f| f.pairs.into_iter().collect()).unwrap_or_default()
}

/// What the file holds after a push that confirmed `confirmed` started: the pairs it held that are still plain text (`still_plain`: a pair whose note no longer
/// links to the target, or whose target was published, is forgotten), and the new ones.
pub fn after(held: &BTreeSet<(String, String)>, still_plain: &BTreeSet<(String, String)>, confirmed: &[(String, String)]) -> BTreeSet<(String, String)> {
    held.intersection(still_plain).cloned().chain(confirmed.iter().cloned()).collect()
}

/// Writes `pairs` (an empty set removes nothing: the file holds an empty list).
pub fn save(path: &Path, pairs: &BTreeSet<(String, String)>) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let bytes = serde_json::to_vec(&File { pairs: pairs.iter().cloned().collect() }).map_err(std::io::Error::other)?;
    shale_fsio::write_atomic_private(path, &bytes)
}
