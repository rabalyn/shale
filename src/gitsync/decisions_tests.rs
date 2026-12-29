//! The decisions of the personal-data check stay on the device (SITE-093, SYNC-006).

use crate::git::tests::{write, Env};
use crate::git::*;
use crate::gitsync::{sync, Report};

fn sync_with(env: &Env, v: &std::path::Path, o: &Options) -> Report {
    sync(&env.git, v, o, &TreeLock::default()).unwrap()
}

fn opts(env: &Env) -> Options {
    Options { private_folders: vec!["Adressbuch".into()], ..env.opts("test") }
}

// spec: SITE-093, SYNC-006
#[test]
fn site_093_the_decisions_hold_no_value_and_a_git_sync_never_commits_them() {
    let env = Env::new("guard-decisions");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Plan.md", "Write to ada@example.org, pay DE89 3704 0044 0532 0130 00\n");
    write(&v, "Other.md", "clean\n");
    let text = crate::fsutil::read_to_string(v.join("Plan.md")).unwrap();
    let found = crate::personal_data::scan_files(&[crate::personal_data::ScanFile::text("Plan.md", text)], &[]);
    assert_eq!(found.len(), 2);
    let mut memory = crate::personal_data::Memory::load(&v);
    memory.allow("publish", &found);
    memory.save(crate::git::TreeGuard::shared_test(), &v).unwrap();
    let file = crate::fsutil::read_to_string(v.join(".shale/personal-data.json")).unwrap();
    // the salt, the fingerprints and the stamps are random or hashed digits, where four digits of a value turn up by chance:
    // they are checked for their form and taken out, and nothing else in the file may hold a piece of a value
    let fingerprint = |v: &serde_json::Value| v.as_str().is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()));
    let mut rest: serde_json::Value = serde_json::from_str(&file).unwrap();
    assert!(fingerprint(&rest["salt"].take()), "{file}");
    let entries = rest["entries"].as_array_mut().unwrap();
    assert_eq!(entries.len(), 2, "{file}");
    for entry in entries {
        assert!(fingerprint(&entry["finding"].take()) && entry["stamp"].take().is_u64(), "{file}");
    }
    let rest = rest.to_string();
    for secret in ["ada@example.org", "example.org", "DE89", "3704", "0532"] {
        assert!(!rest.contains(secret), "{secret} is in {rest}");
    }
    assert!(found.iter().all(|f| !f.id.contains("example") && !f.id.contains("DE89")), "{found:?}");
    // a sync commits what is clean and never the decisions
    sync_with(&env, &v, &opts(&env));
    let files = env.git(&v, &["ls-files"]);
    assert!(files.contains("Other.md") && !files.contains("personal-data.json"), "{files}");
}

// spec: SITE-099, SYNC-006
#[test]
fn site_099_the_list_of_clean_notes_stays_on_the_device_and_a_git_sync_never_commits_it() {
    let env = Env::new("guard-clean-list");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Other.md", "clean\n");
    let known = crate::personal_data::Known::default();
    crate::personal_data::scan_vault(&v, &[std::path::Path::new("Other.md")], &[], &known, true, &mut |_, _| true).unwrap();
    assert!(v.join(".shale/personal-scan.json").exists());
    sync_with(&env, &v, &opts(&env));
    let files = env.git(&v, &["ls-files"]);
    assert!(files.contains("Other.md") && !files.contains("personal-scan.json"), "{files}");
}
