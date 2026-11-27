//! What the native host tells the browser about the clip target (CLIP-060, CLIP-074). The host only reads: the
//! settings file, the known vaults and the vault's own setting are opened for reading and never written, and
//! nothing is repaired or moved (the loader of the app would quarantine a broken file, CFG-004).

use crate::known_vaults::{canonical, KnownVaults};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The folder in the clip vault when the settings name none (CLIP-057).
const DEFAULT_FOLDER: &str = "Clips";

/// A vault's own settings are small; a file larger than this is not read.
const MAX_SETTINGS: u64 = 4 * 1024 * 1024;

/// One known vault as the browser sees it: an id and a name, never a path (CLIP-060).
#[derive(Debug, PartialEq, Eq)]
pub struct VaultRef {
    pub id: String,
    pub name: String,
}

/// The clip target (CLIP-057).
#[derive(Debug, PartialEq, Eq)]
pub struct Target {
    pub vault: VaultRef,
    pub folder: String,
    /// The clip vault is stored but no longer a known vault.
    pub missing: bool,
}

/// What every reply of the host carries (CLIP-060).
#[derive(Debug, PartialEq, Eq)]
pub struct View {
    /// None while Shale knows no vault.
    pub target: Option<Target>,
    /// `clipper.rev`, which a `set_target` names as the revision it saw (CLIP-058, CLIP-062).
    pub rev: u64,
    /// The setting of the target vault (CLIP-071): on unless the vault says otherwise.
    pub show_import_dialog: bool,
    pub vaults: Vec<VaultRef>,
}

/// The id of a vault: a hash of its canonical path, so a folder path never goes to the browser (CLIP-060).
pub fn vault_id(path: &Path) -> String {
    let digest = crate::mail::oauth::sha256(canonical(path).to_string_lossy().as_bytes());
    digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn vault_ref(vaults: &KnownVaults, path: &Path) -> VaultRef {
    VaultRef { id: vault_id(path), name: vaults.label_of(path) }
}

/// `clipper.show_import_dialog` of the vault's `.shale/settings.json` (CLIP-071); true (the default) when the
/// file or the key is not there or cannot be read.
fn show_import_dialog(vault: &Path) -> bool {
    let file = vault.join(".shale").join(crate::vault_state::SETTINGS_FILE);
    if std::fs::metadata(&file).map_or(true, |m| m.len() > MAX_SETTINGS) {
        return true;
    }
    let value: Option<Value> = crate::fsutil::read(&file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
    value.and_then(|v| v.get("clipper")?.get("show_import_dialog")?.as_bool()).unwrap_or(true)
}

/// Read the target, its revision and the known vaults from the settings file `config` (CLIP-057, CLIP-058).
/// A missing, unreadable or broken file is a Shale that knows no vault yet.
pub fn read(config: Option<&Path>) -> View {
    locate(config).0
}

/// Where a clip lands for the importer: the clip vault's folder, the clip folder and the vault's setting
/// (CLIP-012). None when Shale knows no clip vault, or the clip vault is missing (the clips wait, CLIP-057).
pub fn import_target(config: Option<&Path>) -> Option<super::import::Target> {
    let (view, path) = locate(config);
    let target = view.target?;
    (!target.missing).then_some(())?;
    Some(super::import::Target { root: path?, folder: target.folder, show_dialog: view.show_import_dialog })
}

fn locate(config: Option<&Path>) -> (View, Option<PathBuf>) {
    let text = config.and_then(|p| crate::fsutil::read_to_string(p).ok()).unwrap_or_default();
    let known = crate::config::Config::parse_text(&text).map(|(c, _newer)| c.vaults).unwrap_or_default();
    let clipper = text.parse::<toml::Table>().ok().and_then(|t| t.get("clipper").and_then(toml::Value::as_table).cloned()).unwrap_or_default();
    let rev = clipper.get("rev").and_then(toml::Value::as_integer).and_then(|n| u64::try_from(n).ok()).unwrap_or(0);
    let folder = clipper.get("folder").and_then(toml::Value::as_str).filter(|f| !f.is_empty()).unwrap_or(DEFAULT_FOLDER).to_string();
    // unset: the vault opened last, the first of the known vaults (CLIP-057)
    let path: Option<PathBuf> = clipper.get("vault").and_then(toml::Value::as_str).filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| known.entries().first().map(|e| e.path.clone()));
    let target = path.as_deref().map(|p| Target { vault: vault_ref(&known, p), folder, missing: !known.contains(p) });
    let show = match &target {
        Some(t) if !t.missing => path.as_deref().is_none_or(show_import_dialog),
        _ => true,
    };
    (View { target, rev, show_import_dialog: show, vaults: known.entries().iter().map(|e| vault_ref(&known, &e.path)).collect() }, path)
}

impl View {
    /// The fields of a reply (CLIP-060); the known vaults only for a `hello`.
    pub fn fields(&self, with_vaults: bool) -> serde_json::Map<String, Value> {
        let mut out = serde_json::Map::new();
        out.insert("target".into(), self.target.as_ref().map_or(Value::Null, |t| json!({ "vault": t.vault.name, "vault_id": t.vault.id, "folder": t.folder, "missing": t.missing })));
        out.insert("rev".into(), json!(self.rev));
        out.insert("show_import_dialog".into(), json!(self.show_import_dialog));
        if with_vaults {
            out.insert("vaults".into(), self.vaults.iter().map(|v| json!({ "id": v.id, "name": v.name })).collect());
        }
        out
    }
}
