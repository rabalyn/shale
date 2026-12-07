//! The tests of the stopgap consent (DMS-043).

use super::*;

// spec: DMS-043, DMS-054
#[test]
fn dms_043_the_answer_is_kept_for_the_vault_it_was_given_for_and_for_no_other() {
    let dir = test_dir::TestDir::new("dms-consent");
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

// spec: DMS-043
#[test]
fn dms_043_the_consent_is_not_in_the_vault_so_a_vault_cannot_bring_it() {
    let dir = test_dir::TestDir::new("dms-consent-place");
    let f = file();
    assert!(!f.starts_with(dir.path()), "it is a file of this computer's data folder: {}", f.display());
    assert!(f.ends_with("paperless-consent.txt"));
}

// spec: DMS-043, DMS-054
#[test]
fn dms_043_answers_given_at_the_same_time_are_all_kept() {
    let dir = test_dir::TestDir::new("dms-consent-race");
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
