//! DATA-064: a checked save looks again after its write, and does not count when the folder went in between.

use crate::git::{drives, TreeLock};
use crate::vault::{place, Saved, Stamp, Vault, AFTER_WRITE};
use std::path::{Path, PathBuf};
use test_dir::TestDir;

/// Where the folder that went is kept until it is back: beside the vault.
fn aside(root: &Path) -> PathBuf {
    root.with_file_name("aside")
}

fn take_vault(root: &Path) {
    std::fs::rename(root, aside(root)).unwrap();
}

fn bring_vault(root: &Path) {
    std::fs::rename(aside(root), root).unwrap();
}

/// The drive goes and leaves its empty mount point.
fn take_drive(root: &Path) {
    let drive = root.join("Drive");
    drives::testing::unmount(&drive);
    std::fs::rename(&drive, aside(root)).unwrap();
    std::fs::create_dir(&drive).unwrap();
}

fn bring_drive(root: &Path) {
    let drive = root.join("Drive");
    std::fs::remove_dir(&drive).unwrap();
    std::fs::rename(aside(root), &drive).unwrap();
    drives::testing::mount(&drive);
}

// spec: DATA-064
#[test]
fn data_064_a_save_whose_folder_went_during_the_write_does_not_count_and_the_next_one_is_no_conflict() {
    // the break: the two `still_there` calls of vault.rs removed (the save counts); or `is_own_unsure` taken out of `check_conflict` (a conflict copy)
    type Change = fn(&Path);
    let ways: [(&str, Change, Change); 2] = [("vault", take_vault, bring_vault), ("drive", take_drive, bring_drive)];
    for (what, take, bring) in ways {
        for (name, note) in [("a.md", true), ("t.txt", false)] {
            let dir = TestDir::new(&format!("second-{what}-{note}"));
            let root = dir.join("vault");
            let drive = root.join("Drive");
            std::fs::create_dir_all(&drive).unwrap();
            let rel = Path::new("Drive").join(name);
            std::fs::write(root.join(&rel), "old\n").unwrap();
            drives::testing::mount(&drive);
            drives::note_listed(&root, || Ok(b"Drive/a.md\0".to_vec())).unwrap();
            let mut vault = Vault::open_existing(&root).unwrap();
            let tree = TreeLock::for_vault(&root).try_hold().unwrap();
            let save = |v: &mut Vault| match note {
                true => v.save_buffer(&tree, &rel, "new\n", Stamp::of("old\n")),
                false => v.save_bytes_checked(&tree, &rel, b"new\n", Stamp::of_bytes(b"old\n")),
            };

            AFTER_WRITE.with(|c| c.set(Some(take)));
            let refused = save(&mut vault).err().unwrap_or_else(|| panic!("{what} {name}: the save counted"));
            assert!(!place::is_gone(&refused), "{what} {name}: the window must show it");
            assert!(refused.to_string().contains(&root.join(&rel).display().to_string()), "{what} {name}: {refused}");

            bring(&root);
            let written = std::fs::read(root.join(&rel)).unwrap();
            assert!(written.ends_with(b"new\n"), "{what} {name}: what was written stays");
            assert!(matches!(save(&mut vault).unwrap(), Saved::Written(_)), "{what} {name}: no conflict");
            assert_eq!(std::fs::read_dir(&drive).unwrap().count(), 1, "{what} {name}: no copy beside it");
            drives::testing::unmount(&drive);
        }
    }
}
