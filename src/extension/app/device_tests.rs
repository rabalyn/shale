//! The computer that syncs an add-on in a vault (EXT-105, EXT-103): what the vault's state holds, who is "here", the old file that is
//! read once, and a claim that is refused when the vault's `.shale` folder is a link out of the vault (SEC-056).

use super::*;
use test_dir::TestDir;

// spec: EXT-105, EXT-103, ZAM-044
#[test]
fn ext_105_the_computer_that_syncs_is_named_in_the_vaults_state_and_only_it_is_here() {
    let dir = TestDir::new("device");
    let root = dir.to_path_buf();
    assert!(load(&root).is_empty(), "no file: no computer");
    assert!(!is_here(&load(&root), "zammad", "laptop"));
    let devices = claim(&root, "zammad", "laptop").unwrap();
    assert_eq!(devices, load(&root));
    assert!(is_here(&devices, "zammad", "laptop") && !is_here(&devices, "zammad", "desktop") && !is_here(&devices, "paper", "laptop"));
    assert!(!is_here(&devices, "zammad", ""), "a computer without a name is never the one");
    // another add-on and another computer are separate, and the last claim wins
    claim(&root, "paper", "desktop").unwrap();
    let devices = claim(&root, "zammad", "desktop").unwrap();
    assert_eq!(devices.get("paper").map(String::as_str), Some("desktop"));
    assert!(is_here(&devices, "zammad", "desktop") && !is_here(&devices, "zammad", "laptop"));
    // it is the `vault/state` of the add-on, `addons.<id>.sync-device` in the settings of the vault (EXT-103)
    let on_disk: Value = serde_json::from_slice(&std::fs::read(VaultData::settings_path(&root)).unwrap()).unwrap();
    assert_eq!((&on_disk["addons"]["zammad"]["sync-device"], &on_disk["addons"]["paper"]["sync-device"]), (&json!("desktop"), &json!("desktop")));
    assert!(!old_path(&root).exists(), "the old file is not written any more");
}

// spec: EXT-105, EXT-103
#[test]
fn ext_105_a_name_that_only_the_old_file_holds_is_taken_into_the_settings_once_and_the_settings_win_after_it() {
    let dir = TestDir::new("device-old");
    let root = dir.to_path_buf();
    std::fs::create_dir_all(root.join(".shale")).unwrap();
    std::fs::write(old_path(&root), r#"{"zammad": "laptop", "paper": "desktop"}"#).unwrap();
    let devices = load(&root);
    assert_eq!((devices.get("zammad").map(String::as_str), devices.get("paper").map(String::as_str)), (Some("laptop"), Some("desktop")));
    let in_settings: Value = serde_json::from_slice(&std::fs::read(VaultData::settings_path(&root)).unwrap()).unwrap();
    assert_eq!(in_settings["addons"]["zammad"]["sync-device"], json!("laptop"), "taken in");
    assert!(old_path(&root).is_file(), "and the old file is left where it is");
    // a claim after that is the settings' business: the old file never takes the name back
    claim(&root, "zammad", "desktop").unwrap();
    assert!(is_here(&load(&root), "zammad", "desktop") && !is_here(&load(&root), "zammad", "laptop"));
    // a file that is not what this reads is no computer
    std::fs::write(old_path(&root), "not json").unwrap();
    assert_eq!(load(&root).len(), 2);
}

// spec: EXT-105
#[cfg(unix)]
#[test]
fn ext_105_a_claim_never_writes_through_a_link_that_leaves_the_vault() {
    let (vault, outside) = (TestDir::new("device-vault"), TestDir::new("device-outside"));
    std::os::unix::fs::symlink(outside.to_path_buf(), vault.join(".shale")).unwrap();
    assert!(claim(&vault.to_path_buf(), "zammad", "laptop").is_err());
    assert!(std::fs::read_dir(outside.to_path_buf()).unwrap().next().is_none(), "nothing was written outside the vault");
}
