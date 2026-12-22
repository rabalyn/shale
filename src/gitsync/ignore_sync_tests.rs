//! The ignore rules and the personal-data guard as the sync cycle applies them (SYNC-089...SYNC-092).

use crate::git::ignore_tests::sources;
use crate::git::tests::{write, Env};
use crate::git::*;
use crate::gitsync::{connect, sync};
use crate::vault_state::VaultSettings;

// spec: SYNC-089, ZAM-011
#[test]
fn turning_sync_on_adds_the_block_once_and_never_touches_the_persons_lines() {
    let env = Env::new("ignore-apply");
    let remote = env.bare();
    let v = env.folder("vault");
    write(&v, ignore::FILE, "# mine\n*.log\n");
    write(&v, "Adressbuch/Max.md", "---\ntype: person\n---\nMax\n");
    write(&v, "Note.md", "note\n");
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, remote.to_str().unwrap()).unwrap();
    assert!(ignore::apply_defaults(crate::git::TreeGuard::shared_test(), &v, &sources().rules()).unwrap());
    let text = ignore::read_raw(&v).unwrap();
    assert!(text.starts_with("# mine\n*.log\n"), "{text}");
    assert!(text.contains("/Adressbuch/\n") && text.contains("/Chat/\n"), "{text}");
    // a second time changes nothing, also when the person turned a rule off meanwhile
    let mut d = ignore::read(&v).unwrap();
    d.set_on("/Chat/", false);
    ignore::write(crate::git::TreeGuard::shared_test(), &v, &d).unwrap();
    let before = ignore::read_raw(&v).unwrap();
    assert!(!ignore::apply_defaults(crate::git::TreeGuard::shared_test(), &v, &sources().rules()).unwrap());
    assert_eq!(ignore::read_raw(&v).unwrap(), before);
    // the sync keeps the address book out of the history, with the push check as well
    let o = Options { private_folders: sources().folders(), ..env.opts("test") };
    let r = sync(&env.git, &v, &o, &TreeLock::default()).unwrap();
    assert!(r.pushed && r.blocked.is_empty(), "{r:?}");
    let files = env.git(&v, &["ls-files"]);
    assert!(files.contains("Note.md") && !files.contains("Adressbuch"), "{files}");
}

// spec: SYNC-089, SYNC-092, ZAM-060
#[test]
fn every_address_book_gets_a_rule_and_a_file_in_the_second_book_is_held_by_the_push_check() {
    use crate::vault_state::{AddressBook, BookKind};
    let settings = VaultSettings {
        address_books: vec![
            AddressBook { name: "Mine".into(), folder: "Kontakte".into(), kind: BookKind::Own, ..Default::default() },
            AddressBook { name: "Work".into(), folder: "Firma/Leute/".into(), kind: BookKind::Zammad, ..Default::default() },
        ],
        ..VaultSettings::default()
    };
    let old_dirs = test_dir::TestDir::new("ignore-books-old");
    for f in ["Zammad-Kontakte", "Zammad-Tickets", "Chat"] {
        std::fs::create_dir_all(old_dirs.join(f)).unwrap();
    }
    let mut vdata = crate::vault_state::VaultData::load(&old_dirs).0;
    vdata.settings = settings;
    let s = ignore::Sources::of(&vdata, &crate::config::Config { chat_archive_folder: "Chat".into(), ..Default::default() });
    let patterns: Vec<String> = s.rules().into_iter().map(|r| r.pattern).collect();
    assert_eq!(patterns, vec!["/addons/", "/Kontakte/", "/Firma/Leute/", "/Zammad-Tickets/", "/Zammad-Kontakte/", "/.shale/paperless.json"], "a folder of the vault that is named like the global chat folder is no source folder (ADDON-039)");
    assert!(s.folders().contains(&"Firma/Leute".to_string()));
    // the push check holds a file of the second book
    let env = Env::new("ignore-books");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Note.md", "a note\n");
    write(&v, "Firma/Leute/Berta.md", "Berta\n");
    let o = Options { private_folders: s.folders(), ..env.opts("test") };
    let r = sync(&env.git, &v, &o, &TreeLock::default()).unwrap();
    assert!(!r.pushed);
    assert_eq!(r.blocked.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec!["Firma/Leute/Berta.md"]);
}

// spec: SYNC-093
#[test]
fn a_tracked_file_that_is_ignored_now_is_found_and_git_rm_cached_stops_tracking_it() {
    let env = Env::new("ignore-tracked");
    let remote = env.bare();
    let v = env.vault("vault", &remote);
    write(&v, "Adressbuch/Max.md", "Max\n");
    write(&v, "Note.md", "note\n");
    assert!(sync(&env.git, &v, &env.opts("test"), &TreeLock::default()).unwrap().pushed);
    assert!(ignore::tracked_but_ignored(&env.git, &v).unwrap().is_empty());
    // the rule comes later: git keeps tracking the file, and keeps syncing it
    write(&v, ignore::FILE, "/Adressbuch/\n");
    assert_eq!(ignore::tracked_but_ignored(&env.git, &v).unwrap(), vec![std::path::PathBuf::from("Adressbuch/Max.md")]);
    write(&v, "Adressbuch/Max.md", "Max, changed\n");
    sync(&env.git, &v, &env.opts("test"), &TreeLock::default()).unwrap();
    assert_eq!(env.git(&remote, &["show", "main:Adressbuch/Max.md"]), "Max, changed", "an ignore rule does not stop a tracked file");

    assert_eq!(ignore::stop_tracking(&env.git, &v, &[std::path::PathBuf::from("Adressbuch/Max.md")]).unwrap(), 1);
    assert!(ignore::tracked_but_ignored(&env.git, &v).unwrap().is_empty());
    assert!(v.join("Adressbuch/Max.md").exists(), "the file stays in the vault");
    let r = sync(&env.git, &v, &env.opts("test"), &TreeLock::default()).unwrap();
    assert!(r.pushed);
    let now = env.git(&remote, &["ls-tree", "-r", "--name-only", "main"]);
    assert!(!now.contains("Adressbuch"), "the remote's tree has no such file any more: {now}");
    // but not the history
    let old = env.git(&remote, &["log", "--all", "--format=%H", "--", "Adressbuch/Max.md"]);
    assert!(!old.is_empty(), "the file stays in the remote's history");
    assert_eq!(env.git(&remote, &["show", &format!("{}^:Adressbuch/Max.md", old.lines().next().unwrap())]), "Max, changed");
}
