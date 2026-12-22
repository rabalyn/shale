//! The tests of the stopgap consent (DMS-043, EXT-449).

use super::*;

// spec: DMS-043, DMS-054
#[test]
fn dms_043_the_answer_is_kept_for_the_vault_it_was_given_for_and_for_no_other() {
    let dir = test_dir::TestDir::new("vault-consent");
    let file = dir.path().join("data").join("paperless-consent.txt");
    let (a, b) = (dir.path().join("vault a"), dir.path().join("vault b"));
    assert!(!given_in(&file, &a), "nothing asked yet: no consent");
    give_in(&file, &a).unwrap();
    give_in(&file, &a).unwrap();
    assert!(given_in(&file, &a));
    assert!(!given_in(&file, &b), "the next vault asks again");
    give_in(&file, &b).unwrap();
    assert!(given_in(&file, &a) && given_in(&file, &b));
    assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 2, "a vault is listed once");
    // a vault of the same name with a line break does not make a line of its own
    assert!(!given_in(&file, Path::new("x\nvault a")));
}

// spec: DMS-043, EXT-449
#[test]
fn dms_043_the_consent_is_not_in_the_vault_so_a_vault_cannot_bring_it() {
    let dir = test_dir::TestDir::new("vault-consent-place");
    for asker in ["paperless-consent", "link-consent-immich"] {
        let f = file(asker);
        assert!(!f.starts_with(dir.path()), "it is a file of this computer's data folder: {}", f.display());
    }
    // the place and name that Paperless' answers were stored under stay, so that they stay valid
    let data = crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir);
    assert_eq!(file("paperless-consent"), data.join("shale").join("paperless-consent.txt"));
    // the name of an asker never leads to another folder
    assert_eq!(file("../x"), data.join("shale").join("---x.txt"));
}

// spec: DMS-043, DMS-054
#[test]
fn dms_043_answers_given_at_the_same_time_are_all_kept() {
    let dir = test_dir::TestDir::new("vault-consent-race");
    let file = dir.path().join("data").join("paperless-consent.txt");
    let roots: Vec<PathBuf> = (0..16).flat_map(|t| (0..25).map(move |i| PathBuf::from(format!("vault-{t}-{i}")))).collect();
    std::thread::scope(|s| {
        for chunk in roots.chunks(25) {
            let file = &file;
            s.spawn(move || {
                for root in chunk {
                    give_in(file, root).unwrap();
                }
            });
        }
    });
    let missing: Vec<&PathBuf> = roots.iter().filter(|r| !given_in(&file, r)).collect();
    assert!(missing.is_empty(), "{} of {} answers were lost", missing.len(), roots.len());
}

// spec: EXT-449
#[test]
fn ext_449_one_asker_s_yes_is_no_yes_for_another() {
    let dir = test_dir::TestDir::new("vault-consent-askers");
    let root = dir.path().join("v");
    give("link-consent-test-askers-a", &root).unwrap();
    assert!(given("link-consent-test-askers-a", &root));
    assert!(!given("link-consent-test-askers-b", &root));
    assert!(!given("paperless-consent", &root));
}
