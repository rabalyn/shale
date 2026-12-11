//! The settings of a sink in the vault (EXT-132): `sinks.<addon-id>.<sink-id>` in `.shale/settings.json`, so they travel with the vault. The host
//! owns three keys (`enabled`, `rules`, `all_confirmed`); every other key is a field of the sink's own `settings_schema`. No secret is here: a
//! secret field is in the keyring (EXT-094, EXT-135).

use crate::vault_state::{PublishSettings, VaultSettings};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The settings of one sink of one add-on in one vault.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct SinkSettings {
    /// The switch of the vault: off, nothing is pushed (EXT-133).
    pub enabled: bool,
    /// Which notes go, for a sink that chooses with the publishing rules (SITE-053 to SITE-057).
    pub rules: PublishSettings,
    /// The person said yes to sending every note of the vault, for a sink that wants the whole vault (EXT-133).
    pub all_confirmed: bool,
    /// The sink's own fields, by the names of its `settings_schema`.
    #[serde(flatten)]
    pub values: Map<String, Value>,
}

impl SinkSettings {
    fn is_default(&self) -> bool {
        *self == SinkSettings::default()
    }
}

/// The settings of sink `sink` of `addon`: all default while the vault has none, or while what it has cannot be read (a broken block never
/// enables a push).
pub fn read(settings: &VaultSettings, addon: &str, sink: &str) -> SinkSettings {
    settings.other.get("sinks").and_then(|s| s.get(addon)).and_then(|a| a.get(sink)).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

/// Puts `new` into the settings of the vault, in place of the sink's block; the other sinks and add-ons are not touched. All default: the block
/// (and an empty add-on block and `sinks` itself) is left out of the file.
pub fn write(settings: &mut VaultSettings, addon: &str, sink: &str, new: &SinkSettings) {
    let mut all = settings.other.remove("sinks").and_then(|v| if let Value::Object(m) = v { Some(m) } else { None }).unwrap_or_default();
    let mut of_addon = all.remove(addon).and_then(|v| if let Value::Object(m) = v { Some(m) } else { None }).unwrap_or_default();
    if new.is_default() {
        of_addon.remove(sink);
    } else if let Ok(v) = serde_json::to_value(new) {
        of_addon.insert(sink.to_string(), v);
    }
    if !of_addon.is_empty() {
        all.insert(addon.to_string(), Value::Object(of_addon));
    }
    if !all.is_empty() {
        settings.other.insert("sinks".to_string(), Value::Object(all));
    }
}
