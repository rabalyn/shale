use super::confirmed::{after, load, path_for, save};
use std::collections::BTreeSet;
use test_dir::TestDir;

fn pair(a: &str, b: &str) -> (String, String) {
    (a.to_string(), b.to_string())
}

// spec: XWIKI-181
#[test]
fn xwiki_181_the_confirmed_links_are_a_device_file_outside_the_vault_that_is_lost_without_harm() {
    let data = TestDir::new("confirmed-data");
    let vault = TestDir::new("confirmed-vault");
    let path = path_for(&data, &vault, "xwiki", "push");
    assert!(path.starts_with(&*data) && !path.starts_with(&*vault), "never below the vault");
    assert_ne!(path, path_for(&data, &data, "xwiki", "push"), "one file per vault");
    assert!(load(&path).is_empty(), "no file: everything is asked");
    save(&path, &BTreeSet::from([pair("A.md", "B.md")])).unwrap();
    assert_eq!(load(&path), BTreeSet::from([pair("A.md", "B.md")]));
    std::fs::write(&path, "not json").unwrap();
    assert!(load(&path).is_empty(), "a damaged file only means that it is asked again");
    assert!(std::fs::read_dir(&*vault).unwrap().next().is_none(), "nothing was written in the vault");
}

// spec: XWIKI-181
#[test]
fn xwiki_181_a_pair_is_forgotten_when_the_link_is_gone_or_the_target_is_published_and_new_ones_are_added() {
    let held = BTreeSet::from([pair("A.md", "B.md"), pair("A.md", "C.md"), pair("D.md", "B.md")]);
    let still = BTreeSet::from([pair("A.md", "B.md"), pair("D.md", "B.md")]);
    let kept = after(&held, &still, &[pair("A.md", "E.md")]);
    assert_eq!(kept, BTreeSet::from([pair("A.md", "B.md"), pair("D.md", "B.md"), pair("A.md", "E.md")]));
}
