//! The settings of a sink in the vault (EXT-132): `sinks.<addon-id>.<sink-id>` in `.shale/settings.json`, so they travel with the vault. The host
//! owns three keys (`enabled`, `rules`, `all_confirmed`); every other key is a field of the sink's own `settings_schema`. No secret is here: a
//! secret field is in the keyring (EXT-094, EXT-135).

use crate::vault_state::{PublishSettings, VaultSettings};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The key of the vault's settings that keeps the blocks of sinks that could not be read when they were replaced.
pub const BROKEN: &str = "sinks_broken";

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
    // a block that cannot be read is read as default (it never enables a push); replacing it must not lose what it held: it is kept under
    // `sinks_broken` first (#1394)
    if let Some(old) = of_addon.get(sink).filter(|v| serde_json::from_value::<SinkSettings>((*v).clone()).is_err()) {
        let mut kept = settings.other.remove(BROKEN).and_then(|v| if let Value::Object(m) = v { Some(m) } else { None }).unwrap_or_default();
        kept.insert(format!("{addon}.{sink}.broken-{}", crate::fsutil::broken_stamp()), old.clone());
        settings.other.insert(BROKEN.to_string(), Value::Object(kept));
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // spec: EXT-132, EXT-138, EXT-288
    #[test]
    fn ext_132_a_block_that_cannot_be_read_is_kept_before_the_next_change_replaces_it() {
        let mut settings = VaultSettings::default();
        let broken = json!({"enabled": "yes", "space": "Docs", "url": "https://wiki.example/"});
        settings.other.insert("sinks".into(), json!({"paper": {"push": broken.clone()}}));
        assert_eq!(read(&settings, "paper", "push"), SinkSettings::default(), "a broken block never enables a push");
        write(&mut settings, "paper", "push", &SinkSettings { enabled: true, ..SinkSettings::default() });
        assert!(read(&settings, "paper", "push").enabled);
        let kept = settings.other.get(BROKEN).and_then(Value::as_object).expect("the old block is kept");
        assert_eq!(kept.len(), 1);
        assert_eq!(kept.values().next(), Some(&broken));
        assert!(kept.keys().next().is_some_and(|k| k.starts_with("paper.push.broken-")));
        // a block that reads is replaced without a copy
        write(&mut settings, "paper", "push", &SinkSettings::default());
        assert_eq!(settings.other.get(BROKEN).and_then(Value::as_object).map(|m| m.len()), Some(1));
    }
}
