use super::setting::*;
use crate::config::Config;
use crate::source_folders::source_folders;
use crate::vault_state::VaultData;
use std::fs;

fn vault(tag: &str) -> (test_dir::TestDir, VaultData) {
    let d = test_dir::TestDir::new(tag);
    let data = VaultData::load(&d).0;
    (d, data)
}

// spec: ADDON-008
#[test]
fn addon_008_a_valid_folder_is_stored_as_the_checked_name() {
    let (d, mut data) = vault("addons-field-ok");
    let sources = source_folders(&data, &Config::default());
    assert_eq!(change(&d, &mut data.settings, " Quellen \\ auto/ ", &sources), Outcome::Changed);
    assert_eq!(data.settings.addons_folder, "Quellen/auto");
    assert_eq!(change(&d, &mut data.settings, "Quellen/auto/", &sources), Outcome::Same);
    assert_eq!(change(&d, &mut data.settings, "addons", &sources), Outcome::Changed, "back to the default");
}

// spec: ADDON-008
#[test]
fn addon_008_an_invalid_folder_keeps_the_old_one_and_says_why() {
    let (d, mut data) = vault("addons-field-bad");
    let sources = source_folders(&data, &Config::default());
    for bad in ["", ".", "..", "../x", "/abs", "C:\\x", "\\\\server\\share", ".shale", ".git/x", "a:b"] {
        let Outcome::Refused(why) = change(&d, &mut data.settings, bad, &sources) else { panic!("{bad:?} must be refused") };
        assert!(why.starts_with("Addons folder: ") && why.ends_with("“addons” stays."), "{bad:?}: {why}");
        assert_eq!(data.settings.addons_folder, "addons");
    }
}

// spec: ADDON-008, ADDON-020
#[test]
fn addon_008_while_the_sources_have_folders_the_change_is_refused_because_the_move_is_not_built() {
    let (d, mut data) = vault("addons-field-sources");
    let sources = source_folders(&data, &Config::default());
    // the old folders outside the addons folder do not matter: the move will take them to wherever the setting points
    fs::create_dir_all(d.join("Chat")).unwrap();
    assert_eq!(change(&d, &mut data.settings, "Quellen", &sources), Outcome::Changed);
    // a source folder below the addons folder does
    data.settings.addons_folder = "addons".into();
    fs::create_dir_all(d.join("addons").join("Chat")).unwrap();
    let Outcome::Refused(why) = change(&d, &mut data.settings, "Quellen", &sources) else { panic!("refused") };
    assert!(why.contains("not built yet") && why.contains("“addons” stays"), "{why}");
    assert_eq!(data.settings.addons_folder, "addons");
    // naming the same folder again is no change, and no refusal
    assert_eq!(change(&d, &mut data.settings, "addons", &sources), Outcome::Same);
}

// spec: ADDON-008
#[test]
fn addon_008_the_field_keeps_a_refused_text_and_shows_the_setting_again_after_a_success() {
    let (d, mut data) = vault("addons-field-state");
    let sources = source_folders(&data, &Config::default());
    let mut field = FolderField::default();
    assert_eq!(field.shown(&data.settings), "addons", "the default is shown");
    assert!(!field.commit(&d, &mut data.settings, &sources), "nothing typed");
    field.draft = Some("../x".into());
    assert!(!field.commit(&d, &mut data.settings, &sources));
    assert_eq!(field.shown(&data.settings), "../x", "the text stays to be corrected");
    assert!(field.problem.as_deref().is_some_and(|p| p.contains("stays")));
    field.draft = Some("Quellen".into());
    assert!(field.commit(&d, &mut data.settings, &sources));
    assert_eq!((field.shown(&data.settings), field.problem.is_none()), ("Quellen", true));
    field.draft = Some("Quellen".into());
    assert!(!field.commit(&d, &mut data.settings, &sources), "the same folder is no change");
    assert!(field.draft.is_none());
}
