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

// spec: EXT-441
#[test]
fn ext_441_a_full_disk_at_any_write_step_leaves_the_old_or_the_new_answers() {
    use shale_fsio::fault::{self, Fault, Step};
    let kept = || {
        let dir = test_dir::TestDir::new("vault-consent-full");
        let file = dir.path().join("consent.txt");
        give_in(&file, Path::new("vault a")).unwrap();
        (dir, file)
    };
    let (_dir, file) = kept();
    // (a fault that never fires, to learn the steps)
    let armed = fault::arm(Step::MoveRemove, usize::MAX, Fault::Error);
    give_in(&file, Path::new("vault b")).unwrap();
    let steps = fault::seen();
    drop(armed);
    assert!(steps.contains(&Step::Write) && steps.contains(&Step::Rename), "{steps:?}");
    for (i, step) in steps.iter().enumerate() {
        let (dir, file) = kept();
        let armed = fault::arm(*step, steps[..i].iter().filter(|s| *s == step).count(), Fault::NoSpace);
        let result = give_in(&file, Path::new("vault b"));
        drop(armed);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text == "vault a\n" || text == "vault a\nvault b\n", "{step:?}: {text:?}");
        assert!(result.is_err() || text.ends_with("vault b\n"), "{step:?}: a yes that is said to be kept is kept");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "{step:?}: a temporary file is left");
    }
}
