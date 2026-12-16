//! EXT-132: the settings of a sink are kept below `sinks.<addon-id>.<sink-id>` in the vault's settings file.

use super::settings::{read, write, SinkSettings};
use crate::vault_state::VaultSettings;
use serde_json::json;

fn mine() -> SinkSettings {
    let mut s = SinkSettings { enabled: true, ..SinkSettings::default() };
    s.rules.all_notes = true;
    s.values.insert("url".into(), json!("https://wiki.example.org"));
    s
}

// spec: EXT-132
#[test]
fn ext_132_the_sink_settings_are_kept_below_sinks_addon_id_sink_id_in_the_vault_file() {
    let mut settings = VaultSettings::default();
    assert_eq!(read(&settings, "xwiki", "push"), SinkSettings::default(), "no block: all default, nothing enabled");
    write(&mut settings, "xwiki", "push", &mine());
    write(&mut settings, "xwiki", "other", &SinkSettings { enabled: true, ..SinkSettings::default() });
    write(&mut settings, "git", "sync", &SinkSettings { enabled: true, ..SinkSettings::default() });
    // the file as it is written and read again by a Shale that knows nothing of sinks: the block is kept as it was
    let text = serde_json::to_string(&settings).unwrap();
    let back: VaultSettings = serde_json::from_str(&text).unwrap();
    assert_eq!(read(&back, "xwiki", "push"), mine());
    assert!(read(&back, "xwiki", "other").enabled && read(&back, "git", "sync").enabled);
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["sinks"]["xwiki"]["push"]["url"], "https://wiki.example.org", "a field of the sink's own is a key of its block");
    assert_eq!(value["sinks"]["xwiki"]["push"]["rules"]["all_notes"], true);
    // changing one sink leaves the others alone
    write(&mut settings, "xwiki", "push", &SinkSettings::default());
    assert_eq!(read(&settings, "xwiki", "push"), SinkSettings::default());
    assert!(read(&settings, "xwiki", "other").enabled && read(&settings, "git", "sync").enabled);
    // all default: the blocks are left out of the file
    write(&mut settings, "xwiki", "other", &SinkSettings::default());
    write(&mut settings, "git", "sync", &SinkSettings::default());
    assert!(settings.other.get("sinks").is_none(), "{:?}", settings.other);
}

// spec: EXT-132
#[test]
fn ext_132_a_block_that_cannot_be_read_never_enables_a_push() {
    let mut settings = VaultSettings::default();
    settings.other.insert("sinks".into(), json!({"xwiki": {"push": {"enabled": "yes please", "rules": 7}}}));
    assert!(!read(&settings, "xwiki", "push").enabled);
    settings.other.insert("sinks".into(), json!([1, 2]));
    assert_eq!(read(&settings, "xwiki", "push"), SinkSettings::default());
    // writing over a broken block replaces it
    write(&mut settings, "xwiki", "push", &mine());
    assert_eq!(read(&settings, "xwiki", "push"), mine());
}
