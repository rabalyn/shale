use super::*;
use crate::vault_state::{AddressBook, VaultData};
use std::fs;

// spec: ADDON-001, CFG-006
#[test]
fn addon_001_the_addons_folder_is_a_vault_setting_that_defaults_to_addons_and_is_kept_in_the_vault() {
    let dir = test_dir::TestDir::new("addons-setting");
    let (mut data, _) = VaultData::load(&dir);
    assert_eq!(data.settings.addons_folder, "addons");
    assert_eq!(DEFAULT_FOLDER, "addons");
    data.save().unwrap();
    let text = fs::read_to_string(dir.join(".shale").join(crate::vault_state::SETTINGS_FILE)).unwrap();
    assert!(!text.contains("addons_folder"), "the default is left out of the file: {text}");
    // another folder is written to the vault's own settings and read again
    data.settings.addons_folder = "Quellen".into();
    data.save().unwrap();
    let text = fs::read_to_string(dir.join(".shale").join(crate::vault_state::SETTINGS_FILE)).unwrap();
    assert!(text.contains("\"addons_folder\": \"Quellen\""), "{text}");
    let (again, problems) = VaultData::load(&dir);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(again.settings.addons_folder, "Quellen");
}

// spec: ADDON-039
#[test]
fn addon_039_the_two_global_folders_are_converted_once_at_start_a_nested_value_becomes_its_last_name_and_the_default_stays() {
    use crate::config::Config;
    let old = "version = 3\nchat_archive_folder = \"Archive/Chat\"\n\n[clipper]\nfolder = \"/Old/webclipper/\"\nrev = 4\n";
    let (c, newer) = Config::parse_text(old).unwrap();
    assert!(!newer);
    assert_eq!((c.chat_archive_folder.as_str(), c.clipper.folder(), c.clipper.rev, c.version), ("Chat", "webclipper", 4, 4));
    // the default stays the default
    let (c, _) = Config::parse_text("version = 3\nchat_archive_folder = \"Chat\"\n").unwrap();
    assert_eq!((c.chat_archive_folder.as_str(), c.clipper.folder()), ("Chat", crate::clip::DEFAULT_FOLDER));
    // the file is written as version 4: a second start changes nothing, and a nested value the person sets afterwards below the
    // addons folder is theirs and stays
    let (c, _) = Config::parse_text(old).unwrap();
    let (again, _) = Config::parse_text(&c.file_text()).unwrap();
    assert_eq!((again.chat_archive_folder.as_str(), again.clipper.folder(), again.version), ("Chat", "webclipper", 4));
    let (kept, _) = Config::parse_text("version = 4\nchat_archive_folder = \"Rooms/Chat\"\n\n[clipper]\nfolder = \"Web/Pages\"\n").unwrap();
    assert_eq!((kept.chat_archive_folder.as_str(), kept.clipper.folder()), ("Rooms/Chat", "Web/Pages"), "a file of version 4 is not converted again");
    // a value that is no folder is left for the checks on use to refuse
    assert_eq!((global::addons_relative(""), global::addons_relative("../x"), global::addons_relative("a\\b/Chat")), (String::new(), "../x".to_string(), "Chat".to_string()));
}

// spec: ADDON-016
#[test]
fn addon_016_these_sources_are_addons_and_each_has_a_default_folder() {
    let list: Vec<(Source, &str)> = Source::ALL.iter().map(|s| (*s, s.default_folder())).collect();
    assert_eq!(list, [(Source::ZammadTickets, "Zammad-Tickets"), (Source::ZammadContacts, "Zammad-Kontakte"), (Source::Chat, "Chat"), (Source::MailImport, "Mail"), (Source::SocialImport, "Social"), (Source::Clips, "Clips")]);
    // every default is a name the checks take, and no two are the same folder
    for (s, f) in &list {
        assert!(path::check_relative(f).is_ok(), "{s:?}");
        assert_eq!(list.iter().filter(|(_, g)| g.eq_ignore_ascii_case(f)).count(), 1, "{f}");
    }
    // every addon says which setting it is when a path is refused
    let names: std::collections::HashSet<&str> = Source::ALL.iter().map(|s| s.setting_name()).collect();
    assert_eq!(names.len(), Source::ALL.len());
}

// spec: ADDON-002
#[test]
fn addon_002_a_source_setting_is_below_the_addons_folder_of_the_vault_and_empty_is_the_default() {
    let dir = test_dir::TestDir::new("addons-source-path");
    let mut settings = VaultSettings::default();
    assert_eq!(source_path(&dir, &settings, Source::Chat, "Chat/work").unwrap().as_path(), Path::new("addons").join("Chat").join("work"));
    assert_eq!(source_path(&dir, &settings, Source::MailImport, "  ").unwrap().as_path(), Path::new("addons").join("Mail"));
    settings.addons_folder = "Quellen".into();
    assert_eq!(source_path(&dir, &settings, Source::Clips, "").unwrap().as_path(), Path::new("Quellen").join("Clips"));
    // a refusal names the setting
    let e = source_path(&dir, &settings, Source::Chat, "../Chat").unwrap_err();
    assert!(e.to_string().starts_with("Chat archive folder: "), "{e}");
    // an addons folder that is no folder stops every use
    settings.addons_folder = ".git".into();
    assert_eq!(source_path(&dir, &settings, Source::Chat, "Chat").unwrap_err().what, "Addons folder");
}

// spec: ADDON-015
#[test]
fn addon_015_the_people_folder_the_own_books_and_the_media_folder_are_no_addons() {
    let mut settings = VaultSettings::default();
    assert!(is_own_folder(&settings, "Adressbuch"), "the default people folder");
    assert!(is_own_folder(&settings, "Adressbuch/Anna"));
    assert!(is_own_folder(&settings, "z_media"));
    assert!(is_own_folder(&settings, "z_media/2026/12"));
    assert!(!is_own_folder(&settings, "Adressbuch2"), "a folder that only starts like it");
    assert!(!is_own_folder(&settings, "addons/Adressbuch"));
    assert!(!is_own_folder(&settings, "z_media_other"));
    settings.address_books = vec![
        AddressBook { name: "Mine".into(), folder: "Leute/Freunde".into(), kind: crate::vault_state::BookKind::Own, ..Default::default() },
        AddressBook { name: "Support".into(), folder: "Kunden".into(), kind: crate::vault_state::BookKind::Zammad, ..Default::default() },
    ];
    assert!(is_own_folder(&settings, "Leute/Freunde/Anna"));
    assert!(!is_own_folder(&settings, "Leute"), "above the book is not the book");
    assert!(!is_own_folder(&settings, "Kunden"), "a Zammad address book is an addon (ADDON-016)");
}
