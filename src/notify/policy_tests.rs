//! The policies of the notification sources of extensions (EXT-063): a keyed map in `NotifyConfig`.

use super::*;
use crate::registry::Key;
use serde_json::json;

// spec: EXT-063
#[test]
fn ext_063_the_policy_of_an_extension_source_is_its_entry_and_the_default_without_one() {
    let key = Key::new("zammad", "tickets").unwrap();
    let mut cfg = NotifyConfig::default();
    assert_eq!(cfg.extension_policy(&key), SourcePolicy::default(), "no entry: on, no quiet time");
    cfg.extensions.insert("zammad/tickets".into(), json!({ "enabled": false, "min_minutes": 10 }));
    assert_eq!(cfg.extension_policy(&key), SourcePolicy { enabled: false, min_minutes: 10 });
    cfg.extensions.insert("zammad/tickets".into(), json!({ "min_minutes": 3 }));
    assert_eq!(cfg.extension_policy(&key), SourcePolicy { enabled: true, min_minutes: 3 }, "a missing field is the default");
    cfg.extensions.insert("zammad/tickets".into(), json!({ "enabled": "no", "min_minutes": -5 }));
    assert_eq!(cfg.extension_policy(&key), SourcePolicy::default(), "a wrong value is the default, the entry stays as it is");
    assert_eq!(cfg.extensions["zammad/tickets"], json!({ "enabled": "no", "min_minutes": -5 }));
    assert_eq!(cfg.extension_policy(&Key::new("zammad", "other").unwrap()), SourcePolicy::default(), "another source");
}

// spec: EXT-063
#[test]
fn ext_063_the_policies_of_extensions_round_trip_with_what_a_newer_shale_added_and_are_left_out_when_empty() {
    let text = r#"{"tasks":{"enabled":false},"extensions":{"mail-extra/inbox":{"enabled":false,"future":[1,2]},"gone/x":7}}"#;
    let cfg: NotifyConfig = serde_json::from_str(text).unwrap();
    assert!(!cfg.tasks.enabled);
    let back: NotifyConfig = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
    assert_eq!(back, cfg);
    assert_eq!(back.extensions["mail-extra/inbox"]["future"], json!([1, 2]));
    assert_eq!(back.extensions["gone/x"], json!(7));
    assert!(!serde_json::to_string(&NotifyConfig::default()).unwrap().contains("extensions"), "the file of before has no such table");
}

// spec: EXT-063
#[test]
fn ext_063_a_built_in_source_still_reads_its_own_field() {
    let mut cfg = NotifyConfig::default();
    cfg.extensions.insert("shale/mail".into(), json!({ "enabled": false }));
    assert_eq!(Source::MAIL.policy(&cfg), SourcePolicy::on(15), "an entry under a core key is not a policy of a built-in source");
}
