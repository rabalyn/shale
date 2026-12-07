//! The checks of the addons folder and of the paths below it, on the text and on the resolved
//! path (ADDON-003 to ADDON-007). Every case runs on every system (DEV-049): the name cases are
//! texts, the link cases make a real symbolic link (Linux, macOS) or junction (Windows) and skip
//! with a said reason where the system does not let the test make one.

use super::path::{addon_path, addons_dir, check_addons_name, check_relative, AddonPathError, Refusal};
use std::fs;
use std::path::Path;

fn vault(tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(tag);
    fs::create_dir_all(d.join(".shale")).unwrap();
    fs::create_dir_all(d.join(".git")).unwrap();
    d
}

use crate::test_links::link_dir;

fn refusal(r: Result<impl std::fmt::Debug, AddonPathError>) -> Refusal {
    r.unwrap_err().why
}

// spec: ADDON-003, ADDON-007, VAULT-018
#[test]
fn addon_003_a_name_that_leaves_the_folder_is_refused() {
    assert_eq!(check_relative(""), Err(Refusal::Empty));
    assert_eq!(check_relative("   "), Err(Refusal::Empty));
    assert_eq!(check_relative("."), Err(Refusal::IsRoot));
    assert_eq!(check_relative("./"), Err(Refusal::IsRoot));
    for bad in ["..", "../x", "a/../b", "a\\..\\b", "a/b/..", " .. "] {
        assert_eq!(check_relative(bad), Err(Refusal::Parent), "{bad}");
    }
    for bad in ["/x", "\\x", "/", "/tmp/x"] {
        assert_eq!(check_relative(bad), Err(Refusal::Absolute), "{bad}");
    }
    for bad in ["C:", "C:\\x", "c:/x", "Z:x", "C:\\"] {
        assert_eq!(check_relative(bad), Err(Refusal::Drive), "{bad}");
    }
    for bad in ["\\\\server\\share", "//server/share", "\\\\server"] {
        assert_eq!(check_relative(bad), Err(Refusal::Unc), "{bad}");
    }
    for bad in ["\\\\?\\C:\\x", "//?/C:/x", "\\\\.\\COM1", "\\\\?\\UNC\\server\\share"] {
        assert_eq!(check_relative(bad), Err(Refusal::Verbatim), "{bad}");
    }
}

// spec: ADDON-003
#[test]
fn addon_003_a_name_a_platform_cannot_hold_is_refused() {
    for bad in ["x/a:b", "a/b?c", "x*y", "q\"r", "a<b", "a|b", "name.", "a/b./c", "CON", "a/NUL.txt", "com1", "tab\tin", "x".repeat(200).as_str()] {
        assert!(matches!(check_relative(bad), Err(Refusal::NotPortable { .. })), "{bad}: {:?}", check_relative(bad));
    }
    let Err(Refusal::NotPortable { part, problems }) = check_relative("Mail/what?") else { panic!("refused") };
    assert_eq!(part, "what?");
    assert!(!problems.is_empty());
    // the same text for the person
    let text = check_relative("x/a:b").unwrap_err().to_string();
    assert!(text.contains("a:b") && text.contains("Windows"), "{text}");
}

// spec: ADDON-003
#[test]
fn addon_003_a_good_name_is_kept_as_a_vault_path() {
    assert_eq!(check_relative("Chat").unwrap().as_path(), Path::new("Chat"));
    assert_eq!(check_relative(" Archiv \\ Chat/ ").unwrap().as_path(), Path::new("Archiv").join("Chat"));
    assert_eq!(check_relative("./a//b/").unwrap().as_path(), Path::new("a").join("b"));
    assert_eq!(check_relative("Zammad-Tickets").unwrap().as_path(), Path::new("Zammad-Tickets"));
    assert_eq!(check_relative("Kontakte ÄÖ").unwrap().as_path(), Path::new("Kontakte ÄÖ"));
}

// spec: ADDON-005
#[test]
fn addon_005_the_addons_folder_cannot_be_shale_or_git_or_the_root_as_text() {
    assert_eq!(check_addons_name(".shale"), Err(Refusal::Reserved(".shale")));
    assert_eq!(check_addons_name(".SHALE/addons"), Err(Refusal::Reserved(".shale")));
    assert_eq!(check_addons_name(".git"), Err(Refusal::Reserved(".git")));
    assert_eq!(check_addons_name(".Git/x"), Err(Refusal::Reserved(".git")));
    assert_eq!(check_addons_name("."), Err(Refusal::IsRoot));
    assert_eq!(check_addons_name(""), Err(Refusal::Empty));
    assert_eq!(check_addons_name("..").unwrap_err(), Refusal::Parent);
    assert_eq!(check_addons_name("addons").unwrap().as_path(), Path::new("addons"));
    assert_eq!(check_addons_name("Quellen/addons").unwrap().as_path(), Path::new("Quellen").join("addons"));
    // a folder that only starts with a dot is fine
    assert!(check_addons_name(".addons").is_ok());
}

// spec: ADDON-005, ADDON-006
#[test]
fn addon_005_the_addons_folder_is_checked_on_the_vault_and_names_itself() {
    let d = vault("addons-dir");
    assert_eq!(addons_dir(&d, "addons").unwrap().as_path(), Path::new("addons"), "a folder that is not there yet is fine");
    fs::create_dir_all(d.join("Quellen/zusatz")).unwrap();
    assert_eq!(addons_dir(&d, "Quellen/zusatz").unwrap().as_path(), Path::new("Quellen").join("zusatz"));
    assert_eq!(refusal(addons_dir(&d, ".")), Refusal::IsRoot);
    assert_eq!(refusal(addons_dir(&d, "")), Refusal::Empty);
    assert_eq!(refusal(addons_dir(&d, ".shale")), Refusal::Reserved(".shale"));
    assert_eq!(refusal(addons_dir(&d, ".git/x")), Refusal::Reserved(".git"));
    assert_eq!(refusal(addons_dir(&d, "../elsewhere")), Refusal::Parent);
    assert_eq!(refusal(addons_dir(&d, "C:\\x")), Refusal::Drive);
    let e = addons_dir(&d, "..").unwrap_err();
    assert_eq!(e.what, "Addons folder");
    assert!(e.to_string().starts_with("Addons folder: "), "{e}");
    // a vault folder that is not there cannot be checked
    assert_eq!(refusal(addons_dir(&d.join("gone"), "addons")), Refusal::NoVault);
}

// spec: ADDON-004, ADDON-005, ADDON-007
#[test]
fn addon_004_a_link_that_leads_out_of_the_vault_is_no_addons_folder() {
    let d = vault("addons-link-out");
    let outside = test_dir::TestDir::new("addons-link-out-target");
    if !link_dir(&outside, &d.join("addons")) {
        return;
    }
    assert!(matches!(refusal(addons_dir(&d, "addons")), Refusal::Link(p) if p == "addons"));
    // and a link in the middle of the name
    fs::create_dir_all(d.join("real")).unwrap();
    // built by components: `cmd` reads a `/` in the path of `mklink` as a switch
    assert!(link_dir(&outside, &d.join("real").join("via")));
    assert!(matches!(refusal(addons_dir(&d, "real/via/deeper")), Refusal::Link(p) if p == "via"));
    // a link that stays in the vault is no way out
    fs::create_dir_all(d.join("inner")).unwrap();
    assert!(link_dir(&d.join("inner"), &d.join("alias")));
    assert_eq!(addons_dir(&d, "alias").unwrap().as_path(), Path::new("alias"));
}

// spec: ADDON-005, ADDON-007
#[test]
fn addon_005_a_link_to_the_root_shale_or_git_is_no_addons_folder() {
    let d = vault("addons-link-special");
    if !link_dir(&d, &d.join("toroot")) {
        return;
    }
    assert_eq!(refusal(addons_dir(&d, "toroot")), Refusal::IsRoot);
    assert!(link_dir(&d.join(".shale"), &d.join("toshale")));
    assert_eq!(refusal(addons_dir(&d, "toshale")), Refusal::Reserved(".shale"));
    assert!(link_dir(&d.join(".git"), &d.join("togit")));
    assert_eq!(refusal(addons_dir(&d, "togit/sub")), Refusal::Reserved(".git"));
}

// spec: ADDON-002, ADDON-006
#[test]
fn addon_002_a_setting_is_relative_to_the_addons_folder_and_names_itself_when_refused() {
    let d = vault("addon-path");
    let ok = addon_path(&d, "addons", "Chat archive folder", "Chat/work").unwrap();
    assert_eq!(ok.as_path(), Path::new("addons").join("Chat").join("work"));
    for (value, why) in
        [("", Refusal::Empty), (".", Refusal::IsRoot), ("..", Refusal::Parent), ("../x", Refusal::Parent), ("/x", Refusal::Absolute), ("C:\\x", Refusal::Drive), ("\\\\s\\share", Refusal::Unc), ("\\\\?\\C:\\x", Refusal::Verbatim)]
    {
        let e = addon_path(&d, "addons", "Chat archive folder", value).unwrap_err();
        assert_eq!((e.what.as_str(), &e.why), ("Chat archive folder", &why), "{value:?}");
        assert!(e.to_string().starts_with("Chat archive folder: "), "{e}");
    }
    // a refusal of the addons folder is the addons folder's, not the setting's
    let e = addon_path(&d, "..", "Chat archive folder", "Chat").unwrap_err();
    assert_eq!((e.what.as_str(), e.why), ("Addons folder", Refusal::Parent));
    // nothing is written by a check
    assert!(!d.join("addons").exists());
}

// spec: ADDON-004, ADDON-006, ADDON-007
#[test]
fn addon_004_a_link_below_the_addons_folder_that_leads_out_stops_the_use_of_a_setting() {
    let d = vault("addon-path-link");
    let outside = test_dir::TestDir::new("addon-path-link-target");
    fs::create_dir_all(d.join("addons")).unwrap();
    if !link_dir(&outside, &d.join("addons/Chat")) {
        return;
    }
    // the setting was fine when it was saved (nothing was there), and is refused on use
    let e = addon_path(&d, "addons", "Chat archive folder", "Chat/room").unwrap_err();
    assert_eq!((e.what.as_str(), e.why), ("Chat archive folder", Refusal::Link("Chat".into())));
    // a link to a place in the vault but outside the addons folder leads out of the addons folder
    fs::create_dir_all(d.join("Notes")).unwrap();
    assert!(link_dir(&d.join("Notes"), &d.join("addons/Mine")));
    assert_eq!(addon_path(&d, "addons", "Mail import folder", "Mine").unwrap_err().why, Refusal::Link("Mine".into()));
    // a link inside the addons folder that stays inside is fine
    fs::create_dir_all(d.join("addons/Real")).unwrap();
    assert!(link_dir(&d.join("addons/Real"), &d.join("addons/Alias")));
    assert_eq!(addon_path(&d, "addons", "Mail import folder", "Alias/sub").unwrap().as_path(), Path::new("addons").join("Alias").join("sub"));
    // a link to the addons folder itself is no folder below it
    assert!(link_dir(&d.join("addons"), &d.join("addons/Self")));
    assert!(addon_path(&d, "addons", "Mail import folder", "Self").is_err());
}

// spec: ADDON-006
#[test]
fn addon_006_the_check_is_made_again_on_use_with_the_state_of_the_disk() {
    let d = vault("addon-path-again");
    assert!(addon_path(&d, "addons", "Clip folder", "Clips").is_ok());
    let outside = test_dir::TestDir::new("addon-path-again-target");
    // the addons folder turns into a link to the outside between the two calls
    if !link_dir(&outside, &d.join("addons")) {
        return;
    }
    assert!(matches!(addon_path(&d, "addons", "Clip folder", "Clips").unwrap_err().why, Refusal::Link(_)));
    assert!(!outside.join("Clips").exists(), "nothing was written");
}

// spec: ADDON-007
#[test]
fn addon_007_a_link_that_leads_nowhere_is_refused() {
    let d = vault("addon-path-dangling");
    let outside = test_dir::TestDir::new("addon-path-dangling-target");
    let gone = outside.join("gone");
    fs::create_dir_all(&gone).unwrap();
    fs::create_dir_all(d.join("addons")).unwrap();
    if !link_dir(&gone, &d.join("addons/Chat")) {
        return;
    }
    fs::remove_dir_all(&gone).unwrap();
    // on Windows a junction to a removed folder may still be listed; either way it is no folder to write into
    assert!(addon_path(&d, "addons", "Chat archive folder", "Chat").is_err());
}

// spec: ADDON-037, ADDON-007
#[test]
fn addon_037_shared_is_reserved_below_the_addons_folder_in_every_spelling_and_through_a_link() {
    let d = vault("addon-path-shared");
    for value in ["shared", "Shared", "SHARED/Mail", "shared/data"] {
        let e = addon_path(&d, "addons", "Mail import folder", value).unwrap_err();
        assert_eq!((e.what.as_str(), e.why), ("Mail import folder", Refusal::Reserved("shared")), "{value}");
    }
    // a name that only starts with it, and `shared` deeper down, are ordinary folders
    assert!(addon_path(&d, "addons", "Mail import folder", "sharedmail").is_ok());
    assert!(addon_path(&d, "addons", "Mail import folder", "Mail/shared").is_ok());
    // a link below the addons folder that leads into `shared/` is no way round the name
    fs::create_dir_all(d.join("addons/shared")).unwrap();
    if link_dir(&d.join("addons/shared"), &d.join("addons/Alias")) {
        assert_eq!(addon_path(&d, "addons", "Mail import folder", "Alias").unwrap_err().why, Refusal::Reserved("shared"));
    }
}
