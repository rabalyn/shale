//! The computer that syncs an add-on in a vault (EXT-105): what the file holds, who is "here", and a claim that is refused
//! when the vault's `.shale` folder is a link out of the vault (SEC-056).

use super::*;
use test_dir::TestDir;

// spec: EXT-105
#[test]
fn ext_105_the_computer_that_syncs_is_named_in_the_vault_and_only_it_is_here() {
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
    assert!(root.join(".shale").join(FILE).is_file());
    // a file that is not what this reads is no computer, and the next claim writes it again
    std::fs::write(root.join(".shale").join(FILE), "not json").unwrap();
    assert!(load(&root).is_empty());
    assert!(is_here(&claim(&root, "zammad", "laptop").unwrap(), "zammad", "laptop"));
}

// spec: EXT-105
#[cfg(unix)]
#[test]
fn ext_105_a_claim_never_writes_through_a_link_that_leaves_the_vault() {
    let (vault, outside) = (TestDir::new("device-vault"), TestDir::new("device-outside"));
    std::os::unix::fs::symlink(outside.to_path_buf(), vault.join(".shale")).unwrap();
    assert!(claim(&vault.to_path_buf(), "zammad", "laptop").is_err());
    assert!(!outside.join(FILE).exists(), "nothing was written outside the vault");
}
