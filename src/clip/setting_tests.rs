//! The clip target as a setting of Shale (CLIP-057, CLIP-058, CLIP-062, CLIP-063).

use super::setting::{check_folder, ClipperConfig, Dropped};
use super::{target, SetTarget};
use crate::config::Config;
use crate::known_vaults::KnownVaults;
use std::path::{Path, PathBuf};
use test_dir::TestDir;

/// The known vaults in this order, the first one opened last.
fn known(paths: &[&Path]) -> KnownVaults {
    let mut k = KnownVaults::default();
    for p in paths.iter().rev() {
        k.add(p);
    }
    k
}

/// Two vault folders in a test folder.
fn two(tag: &str) -> (TestDir, PathBuf, PathBuf) {
    let dir = TestDir::new(tag);
    let (a, b) = (dir.join("a"), dir.join("b"));
    std::fs::create_dir(&a).unwrap();
    std::fs::create_dir(&b).unwrap();
    let (a, b) = (crate::known_vaults::canonical(&a), crate::known_vaults::canonical(&b));
    (dir, a, b)
}

fn request(vault: &Path, folder: &str, rev: u64) -> SetTarget {
    SetTarget { vault: target::vault_id(vault), folder: folder.into(), rev }
}

/// What the file says after it was written and read again, as Shale does between two runs.
fn again(c: &Config) -> Config {
    Config::parse_text(&c.file_text()).unwrap().0
}

// spec: CLIP-057
#[test]
fn clip_057_the_target_has_defaults_an_old_file_loads_and_a_bad_folder_name_is_refused() {
    assert_eq!(Config::default().clipper, ClipperConfig { vault: None, folder: "Clips".into(), rev: 0 });
    // an old file has no such table, a new one may miss fields, a broken one is the defaults
    assert_eq!(Config::parse_text("version = 3\n").unwrap().0.clipper, ClipperConfig::default());
    let part = Config::parse_text("[clipper]\nrev = 2\n").unwrap().0.clipper;
    assert_eq!((part.vault.as_deref(), part.folder(), part.rev), (None, "Clips", 2));
    let empty = Config::parse_text("[clipper]\nfolder = \"\"\n").unwrap().0.clipper;
    assert_eq!(empty.folder(), "Clips", "an empty folder is the default");
    assert_eq!(Config::parse_text("clipper = 7\n").unwrap().0.clipper, ClipperConfig::default());
    // the file says what it holds, with its description
    let text = Config::default().file_text();
    assert!(text.contains("[clipper]\n# ") && text.contains("\nfolder = \"Clips\"\n") && text.contains("\nrev = 0\n") && !text.contains("\nvault = \"\""), "{text}");

    assert_eq!(check_folder("Web/Clips"), Ok("Web/Clips".into()));
    assert_eq!(check_folder("  A / B "), Ok("A/B".into()));
    assert_eq!(check_folder("A\\B"), Ok("A/B".into()), "both separators work");
    for bad in ["..", "a/../b", "C:\\Clips", "~/Clips", "..."] {
        assert!(check_folder(bad).is_err(), "{bad:?}");
    }

    let (_dir, a, b) = two("clip-057-bad");
    let vaults = known(&[&a, &b]);
    let mut c = ClipperConfig::default();
    assert!(c.choose(&vaults, b.clone(), "../x").is_err());
    assert_eq!(c, ClipperConfig::default(), "a refused choice changes nothing, not even the revision");
}

// spec: CLIP-057
#[test]
fn clip_057_without_a_choice_the_target_is_the_vault_opened_last_and_a_forgotten_vault_stays_set_and_missing() {
    let (dir, a, b) = two("clip-057-vaults");
    let mut vaults = known(&[&a, &b]);
    let mut c = ClipperConfig::default();
    assert_eq!((c.vault_path(&vaults), c.missing(&vaults)), (Some(a.clone()), false));
    assert_eq!(c.vault_path(&KnownVaults::default()), None, "no known vault, no target");
    assert!(!c.missing(&KnownVaults::default()));

    assert_eq!(c.choose(&vaults, b.clone(), "Web"), Ok(true));
    assert_eq!((c.vault_path(&vaults), c.folder().to_string(), c.missing(&vaults)), (Some(b.clone()), "Web".into(), false));

    // Close forgets the vault (VAULT-035): the setting stays and says the vault is missing
    vaults.forget(&b);
    assert_eq!((c.vault_path(&vaults), c.missing(&vaults)), (Some(b.clone()), true));
    let cfg = Config { vaults: vaults.clone(), clipper: c.clone(), ..Config::default() };
    assert_eq!(again(&cfg).clipper, c, "it is in the file too");
    // and the host reports it as missing, with the name of the folder
    let file = dir.join("config.toml");
    std::fs::write(&file, cfg.file_text()).unwrap();
    let view = target::read(Some(&file));
    let t = view.target.unwrap();
    assert_eq!((t.vault.name.as_str(), t.folder.as_str(), t.missing, view.rev), ("b", "Web", true, 1));
    assert!(target::import_target(Some(&file)).is_none(), "the clips wait");
    // it works again when the person picks another vault
    assert_eq!(c.choose(&vaults, a.clone(), "Web"), Ok(true));
    assert!(!c.missing(&vaults));
}

// spec: CLIP-058
#[test]
fn clip_058_every_change_raises_the_revision_by_one_and_an_unchanged_choice_does_not() {
    let (_dir, a, b) = two("clip-058");
    let vaults = known(&[&a, &b]);
    let mut c = ClipperConfig::default();
    assert_eq!(c.choose(&vaults, a.clone(), "Clips"), Ok(false), "the vault opened last and the default folder are what it is");
    assert_eq!(c.rev, 0);
    assert_eq!(c.choose(&vaults, b.clone(), "Clips"), Ok(true));
    assert_eq!(c.choose(&vaults, b.clone(), "Clips"), Ok(false));
    assert_eq!(c.rev, 1);
    assert_eq!(c.choose(&vaults, b.clone(), "Other"), Ok(true));
    assert_eq!(c.choose(&vaults, a.clone(), "Other"), Ok(true));
    assert_eq!(c.rev, 3);
    // written with the settings, in one file
    let cfg = Config { vaults, clipper: c.clone(), ..Config::default() };
    let text = cfg.file_text();
    assert!(text.contains("\nrev = 3\n"), "{text}");
    assert_eq!(again(&cfg).clipper, c);
}

// spec: CLIP-062
#[test]
fn clip_062_a_request_on_the_revision_in_force_for_a_known_vault_and_a_good_folder_is_applied() {
    let (_dir, a, b) = two("clip-062");
    let vaults = known(&[&a, &b]);
    let mut c = ClipperConfig::default();
    assert_eq!(c.apply(&vaults, &request(&b, "Web / Clips", 0)), Ok(()));
    assert_eq!((c.vault_path(&vaults), c.folder(), c.rev), (Some(b.clone()), "Web/Clips", 1));
    // the next request has to know the new revision
    assert_eq!(c.apply(&vaults, &request(&a, "Clips", 1)), Ok(()));
    assert_eq!((c.vault_path(&vaults), c.rev), (Some(a), 2));
    // the same target again still counts (the request was made on the revision in force)
    assert_eq!(c.apply(&vaults, &request(&b, "Clips", 2)), Ok(()));
}

// spec: CLIP-063
#[test]
fn clip_063_a_stale_request_an_unknown_vault_and_a_bad_folder_are_dropped_and_change_nothing() {
    let (_dir, a, b) = two("clip-063");
    let vaults = known(&[&a]);
    let mut c = ClipperConfig::default();
    c.choose(&vaults, a.clone(), "Mine").unwrap();
    let before = c.clone();
    assert_eq!(c.apply(&vaults, &request(&a, "Other", 0)), Err(Dropped::Stale));
    assert_eq!(c.apply(&vaults, &request(&a, "Other", 7)), Err(Dropped::Stale));
    assert_eq!(c.apply(&vaults, &request(&b, "Other", 1)), Err(Dropped::UnknownVault), "b is not a known vault");
    let unknown = SetTarget { vault: "0123456789abcdef0123456789abcdef".into(), folder: "Other".into(), rev: 1 };
    assert_eq!(c.apply(&vaults, &unknown), Err(Dropped::UnknownVault));
    assert!(matches!(c.apply(&vaults, &request(&a, "../Other", 1)), Err(Dropped::Folder(_))));
    assert_eq!(c, before);
    for why in [Dropped::Stale, Dropped::UnknownVault, Dropped::Folder("x".into())] {
        assert!(!why.to_string().is_empty());
    }
}

// spec: CLIP-057, CLIP-062
#[test]
fn clip_057_an_empty_folder_is_the_default_clip_folder_never_the_top_folder_of_the_vault() {
    assert_eq!(super::DEFAULT_FOLDER, "Clips");
    for empty in ["", "  ", "/", ".", " ./ "] {
        assert_eq!(check_folder(empty), Ok("Clips".into()), "{empty:?}");
    }
    let (dir, a, b) = two("clip-057-empty");
    let vaults = known(&[&a, &b]);
    // the field of the Settings dialog
    let mut c = ClipperConfig::default();
    c.choose(&vaults, a.clone(), "Mine").unwrap();
    assert_eq!(c.choose(&vaults, a.clone(), ""), Ok(true));
    assert_eq!((c.folder(), c.rev), ("Clips", 2));
    // a request of the browser with an empty folder
    assert_eq!(c.apply(&vaults, &request(&b, "", 2)), Ok(()));
    assert_eq!((c.vault_path(&vaults), c.folder(), c.rev), (Some(b.clone()), "Clips", 3));
    // the settings file with an empty folder, or none, means the default too, for the host and the importer
    for text in ["[clipper]\nfolder = \"\"\n", "[clipper]\nrev = 1\n", ""] {
        let file = dir.join("config.toml");
        std::fs::write(&file, format!("{text}\n[[vaults]]\nname = \"a\"\npath = {:?}\n", a.to_string_lossy())).unwrap();
        assert_eq!(target::read(Some(&file)).target.unwrap().folder, "Clips", "{text:?}");
        assert_eq!(target::import_target(Some(&file)).unwrap().folder, "Clips");
    }
}

// spec: CLIP-057, ADDON-001
#[test]
fn clip_057_the_importer_takes_the_addons_folder_from_the_settings_of_the_clip_vault() {
    let (dir, a, _b) = two("clip-057-addons");
    let file = dir.join("config.toml");
    std::fs::write(&file, format!("[[vaults]]\nname = \"a\"\npath = {:?}\n", a.to_string_lossy())).unwrap();
    assert_eq!(target::import_target(Some(&file)).unwrap().addons, "addons", "the default while the vault says nothing");
    std::fs::create_dir_all(a.join(".shale")).unwrap();
    std::fs::write(a.join(".shale/settings.json"), r#"{"addons_folder":"Extras"}"#).unwrap();
    assert_eq!(target::import_target(Some(&file)).unwrap().addons, "Extras");
    std::fs::write(a.join(".shale/settings.json"), "not json").unwrap();
    assert_eq!(target::import_target(Some(&file)).unwrap().addons, "addons", "a settings file that cannot be read is the default");
}

// spec: CLIP-071
#[test]
fn clip_071_a_vault_without_the_key_is_not_asked_yet_and_the_key_is_left_out_of_the_file_while_unset() {
    use crate::vault_state::VaultSettings;
    // an old file has no such key: on by default, but not answered
    let old: VaultSettings = serde_json::from_str(r#"{"version":1,"people_dir":"People"}"#).unwrap();
    assert_eq!((old.clipper.show_import_dialog, old.clipper.show()), (None, true));
    assert!(!serde_json::to_string(&old).unwrap().contains("clipper"), "left out while unset");
    for (text, answer) in [(r#"{"clipper":{"show_import_dialog":false}}"#, Some(false)), (r#"{"clipper":{"show_import_dialog":true}}"#, Some(true)), (r#"{"clipper":{}}"#, None), (r#"{"clipper":{"show_import_dialog":"yes"}}"#, None)] {
        let parsed: Result<VaultSettings, _> = serde_json::from_str(text);
        // a wrong type is a file that does not load; it is the loader's to keep (CFG-004), the host reads None
        if let Ok(v) = parsed {
            assert_eq!(v.clipper.show_import_dialog, answer, "{text}");
            assert!(serde_json::to_string(&v).unwrap().contains("clipper") == answer.is_some(), "{text}");
        }
    }
    // the host and the importer read the same key from the file of the vault
    let (dir, a, _b) = two("clip-071-key");
    let config = dir.join("config.toml");
    std::fs::write(&config, format!("[[vaults]]\nname = \"a\"\npath = {:?}\n", a.to_string_lossy())).unwrap();
    assert_eq!(target::import_target(Some(&config)).unwrap().show_dialog, None, "no file: not asked yet");
    std::fs::create_dir_all(a.join(".shale")).unwrap();
    for (text, answer) in [(r#"{"clipper":{"show_import_dialog":false}}"#, Some(false)), (r#"{"clipper":{"show_import_dialog":true}}"#, Some(true)), (r#"{"people_dir":"P"}"#, None), ("{broken", None)] {
        std::fs::write(a.join(".shale").join("settings.json"), text).unwrap();
        assert_eq!(target::import_target(Some(&config)).unwrap().show_dialog, answer, "{text}");
        assert_eq!(target::read(Some(&config)).show_import_dialog, answer.unwrap_or(true), "{text}");
    }
}
