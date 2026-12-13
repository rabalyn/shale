use super::*;
use crate::config::{FileSort, MailAccount};

/// Words of a person's own that must never reach the facts.
pub(crate) const PERSONAL: [&str; 12] = [
    "ada-private-vault",
    "Ada Private Mail",
    "imap.secret-host.example",
    "ada.secret@example.org",
    "secret-pandoc",
    "Secret chat folder",
    "secret-layout",
    "ghp_SECRETTOKEN",
    "tok-SECRET",
    "secret-addon-config",
    "Quarterly layoffs plan",
    "ada.example.org",
];

/// A configuration full of personal data, with a few switches, numbers and choices changed.
pub(crate) fn hostile_config() -> Config {
    let mut cfg =
        Config { vault: Some("/home/ada-private-vault".into()), pandoc_path: "/opt/secret-pandoc/bin/pandoc".into(), chat_archive_folder: "Secret chat folder".into(), keyboard_layout: Some("secret-layout".into()), ..Config::default() };
    cfg.mail_accounts.push(MailAccount { id: "ada".into(), name: "Ada Private Mail".into(), host: "imap.secret-host.example".into(), user: "ada.secret@example.org".into(), ..Default::default() });
    cfg.other.insert("ghp_SECRETTOKEN".into(), serde_json::json!(12345));
    cfg.addons.insert("secret-addon-config".into(), serde_json::json!({"token": "tok-SECRET"}));
    cfg.dismissed_hints.push("Quarterly layoffs plan".into());
    cfg.mail_sync_minutes = 7;
    cfg.vim_mode = true;
    cfg.file_sort = FileSort::ModifiedDesc;
    cfg
}

pub(crate) fn inputs<'a>(cfg: &'a Config, addons: Vec<(String, String)>) -> Inputs<'a> {
    Inputs { cfg, view: "note", scale: 1.3, notes: Some(1_234), addons, session: Some("wayland".into()) }
}

// spec: DEV-131
#[test]
fn dev_131_the_facts_hold_no_personal_data_and_name_the_settings_that_differ() {
    let cfg = hostile_config();
    let addons = vec![("caldav".to_string(), "1.2.3".to_string()), ("Ada's Private Add-on/ada.example.org".to_string(), "v9 Quarterly layoffs plan".to_string())];
    let meta = Meta::build(&inputs(&cfg, addons));
    let (json, text) = (meta.to_json(), meta.to_text());
    for needle in PERSONAL {
        assert!(!json.contains(needle) && !text.contains(needle), "{needle} reached the facts: {json}");
    }
    // not vacuous: the switches, numbers and choices that differ are there, and the plain facts
    for (key, value) in [("mail_sync_minutes", "7"), ("vim_mode", "true"), ("file_sort", "\"ModifiedDesc\"")] {
        assert_eq!(meta.settings.get(key).map(ToString::to_string).as_deref(), Some(value), "{key} in {json}");
    }
    assert!(!meta.settings.contains_key("vault") && !meta.settings.contains_key("pandoc_path") && !meta.settings.contains_key("ghp_SECRETTOKEN"), "{json}");
    assert_eq!(meta.addons, [Addon { id: "caldav".into(), version: "1.2.3".into() }, Addon { id: "other".into(), version: "?".into() }]);
    assert_eq!((meta.session, meta.scale, meta.vault, meta.view.as_str()), (Session::Wayland, 1.25, "1 000 to 5 000 notes", "note"));
    assert!(json.contains("\"shale\":") && text.contains("Vault: 1 000 to 5 000 notes") && text.contains("mail_sync_minutes=7"), "{text}");
}

// spec: DEV-131
#[test]
fn dev_131_a_default_configuration_has_no_differing_settings_and_the_size_classes_cover_every_count() {
    assert!(settings_that_differ(&Config::default()).is_empty());
    let classes: Vec<&str> = [None, Some(0), Some(1), Some(99), Some(100), Some(999), Some(1_000), Some(4_999), Some(5_000), Some(19_999), Some(20_000)].into_iter().map(size_class).collect();
    assert_eq!(
        classes,
        ["no vault", "empty", "under 100 notes", "under 100 notes", "100 to 1 000 notes", "100 to 1 000 notes", "1 000 to 5 000 notes", "1 000 to 5 000 notes", "5 000 to 20 000 notes", "5 000 to 20 000 notes", "over 20 000 notes"]
    );
    assert_eq!([Some("x11"), Some("tty"), None].map(Session::of), [Session::X11, Session::Other, Session::Unknown]);
}
