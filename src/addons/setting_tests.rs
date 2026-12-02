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

// spec: ADDON-008, ADDON-006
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
fn addon_008_while_the_sources_have_folders_the_change_asks_to_move_them_and_a_taken_name_is_refused() {
    let (d, mut data) = vault("addons-field-sources");
    let sources = source_folders(&data, &Config::default());
    // the old folders outside the addons folder do not matter: the move takes them to wherever the setting points
    fs::create_dir_all(d.join("Chat")).unwrap();
    assert_eq!(change(&d, &mut data.settings, "Quellen", &sources), Outcome::Changed);
    // a source folder below the addons folder does: the person is asked, and the setting stays until the folder is moved
    data.settings.addons_folder = "addons".into();
    fs::create_dir_all(d.join("addons").join("Chat")).unwrap();
    assert_eq!(change(&d, &mut data.settings, "Quellen", &sources), Outcome::Move { from: "addons".into(), to: "Quellen".into() });
    assert_eq!(data.settings.addons_folder, "addons");
    // a folder of that name is there already: nothing is merged
    fs::create_dir_all(d.join("Quellen")).unwrap();
    let Outcome::Refused(why) = change(&d, &mut data.settings, "Quellen", &sources) else { panic!("refused") };
    assert!(why.contains("exists already") && why.contains("“addons” stays"), "{why}");
    assert_eq!(data.settings.addons_folder, "addons");
    // naming the same folder again is no change, and no refusal
    assert_eq!(change(&d, &mut data.settings, "addons", &sources), Outcome::Same);
}

// spec: ADDON-008
#[test]
fn addon_008_the_question_waits_in_the_field_and_the_answer_sets_or_keeps_the_setting() {
    let (d, mut data) = vault("addons-field-ask");
    fs::create_dir_all(d.join("addons").join("Mail")).unwrap();
    let sources = source_folders(&data, &Config::default());
    let mut field = FolderField { draft: Some("Quellen".into()), ..Default::default() };
    assert!(!field.commit(&d, &mut data.settings, &sources), "the setting does not change before the answer");
    assert_eq!(field.ask, Some(("addons".into(), "Quellen".into())));
    field.moved(&mut data.settings);
    assert_eq!((data.settings.addons_folder.as_str(), field.ask.is_none(), field.draft.is_none()), ("Quellen", true, true));
    // no: the setting stays and the field shows it again
    data.settings.addons_folder = "addons".into();
    field.draft = Some("Quellen".into());
    field.commit(&d, &mut data.settings, &sources);
    field.declined(Some("could not be moved".into()));
    assert_eq!((data.settings.addons_folder.as_str(), field.ask.is_none(), field.shown(&data.settings), field.problem.as_deref()), ("addons", true, "addons", Some("could not be moved")));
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
