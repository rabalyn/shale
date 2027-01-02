//! DATA-050: nothing is written into a vault whose folder is gone, and no write makes the folder again.

use super::*;
use crate::git::{TreeGuard, TreeLock};
use crate::vault::{Stamp, Vault, VaultPath};
use test_dir::TestDir;

/// Every file and folder below `dir` with the bytes of the files, sorted.
fn listing(dir: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    let mut found = Vec::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(folder) = open.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let inside = path.strip_prefix(dir).unwrap().to_path_buf();
            if path.is_dir() {
                found.push((inside, None));
                open.push(path);
            } else {
                found.push((inside, Some(std::fs::read(&path).unwrap())));
            }
        }
    }
    found.sort();
    found
}

/// A vault with a note and a drawing in a folder of its own inside a temporary one, open, with the lock of the vault.
fn open_vault(tag: &str) -> (TestDir, PathBuf, Vault, TreeGuard) {
    let dir = TestDir::new(&format!("place-{tag}"));
    let root = dir.join("vault");
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("N.md"), "old\n").unwrap();
    std::fs::write(root.join("sub").join("D.excalidraw"), "{}").unwrap();
    let vault = Vault::open_existing(&root).unwrap();
    let tree = TreeLock::for_vault(&root).try_hold().unwrap();
    (dir, root, vault, tree)
}

// spec: DATA-050
#[test]
fn data_050_a_folder_that_is_gone_or_no_folder_is_refused_until_it_is_back() {
    // the break: `check` of vault/place.rs returning `Ok(())` without looking
    let (dir, root, _vault, tree) = open_vault("check");
    let (before, asked) = (looks(), was_refused(&root));
    assert!(!asked && looks() == before, "asking what the last look said looks at nothing");
    tree.covers(&root).unwrap();
    assert_eq!(looks() - before, 1, "one look for a write");

    std::fs::rename(&root, dir.join("elsewhere")).unwrap();
    let refused = tree.covers(&root).unwrap_err();
    assert!(is_gone(&refused) && refused.to_string().contains(&root.display().to_string()), "the words name the folder: {refused}");
    assert!(was_refused(&root) && !root.exists(), "and the folder is not made");
    assert!(!is_gone(&io::Error::other("something else")));

    std::fs::write(&root, "a file").unwrap();
    assert!(check(&root).is_err(), "a file at the path is no vault");
    std::fs::remove_file(&root).unwrap();

    std::fs::rename(dir.join("elsewhere"), &root).unwrap();
    check(&root).unwrap();
    assert!(!was_refused(&root), "back: nothing is refused any more");
}

/// One writer of the vault. True: it said that it did not write.
type Writer = (&'static str, fn(&mut Vault, &TreeGuard, &Path) -> bool);

fn writers() -> [Writer; 14] {
    [
        ("save", |v, t, _| v.save_checked(t, Path::new("N.md"), "new\n", Stamp::of("old\n")).is_err()),
        ("new note", |v, t, _| v.create_file(t, &Path::new("sub").join("New.md"), "new\n").is_err()),
        ("new folder", |v, t, _| v.create_folder(t, &VaultPath::new(&Path::new("a").join("b")).unwrap()).is_err()),
        ("trash", |_, t, root| crate::vault::move_to_trash(t, root, Path::new("N.md")).is_err()),
        ("copy to the trash", |_, t, root| crate::vault::copy_to_trash(t, root, Path::new("N.md")).is_err()),
        ("bytes to the trash", |v, t, _| v.trash_bytes(t, Path::new("N.md"), "original", b"old\n").is_err()),
        ("rename", |v, t, _| v.rename(t, Path::new("N.md"), Path::new("M.md"), true).is_err()),
        ("move", |v, t, _| v.move_only(t, Path::new("N.md"), Path::new("M.md")).is_err()),
        ("restore from the trash", |v, t, _| v.restore(t, &Path::new(crate::vault::TRASH_DIR).join("2026-01-01").join("X.md")).is_err()),
        ("note of a trashed folder", |_, t, root| {
            // (best effort, it says nothing: the test looks that nothing was made)
            crate::trash::note_folder(t, root, &Path::new(crate::vault::TRASH_DIR).join("2026-01-01"), Path::new("sub"), Path::new("sub"));
            true
        }),
        ("private file", |v, t, _| v.create_file_private(t, &Path::new("chats").join("C.md"), "text\n").is_err()),
        ("export into the vault", |_, t, root| {
            let file = root.join("exports").join("N.html");
            match crate::vault::ExportPlace::of(root, &file, Some(t)) {
                Ok(place) => crate::vault::write_export(root, place, b"x").is_err(),
                Err(_) => true,
            }
        }),
        ("attachment", |v, t, _| v.save_bytes_keeping(t, &Path::new("files").join("a.bin"), b"abc", Stamp::of(""), None).is_err()),
        ("vault settings", |_, _, root| {
            let settings = crate::vault_state::VaultData::settings_path(root);
            !matches!(crate::vault_state::save(&settings, &crate::vault_state::VaultSettings::default(), true), Ok(true))
        }),
    ]
}

// spec: DATA-050
#[test]
fn data_050_no_writer_makes_the_folder_of_a_vault_that_is_gone() {
    // the break: `fsutil::make_dirs_in(root, dir)` made `std::fs::create_dir_all(dir)` in shale-fsio, or `TreeGuard::covers` without its look
    for (renamed, (what, write)) in [false, true].into_iter().flat_map(|r| writers().into_iter().map(move |w| (r, w))) {
        let (dir, root, mut vault, tree) = open_vault("writers");
        let kept = listing(&root);
        if renamed {
            std::fs::rename(&root, dir.join("elsewhere")).unwrap();
        } else {
            std::fs::remove_dir_all(&root).unwrap();
        }
        assert!(write(&mut vault, &tree, &root), "{what}: says that nothing was written");
        assert!(!root.exists(), "{what}: the folder is not made again");
        if renamed {
            assert_eq!(listing(&dir.join("elsewhere")), kept, "{what}: the vault that was moved away is as it was");
            assert_eq!(listing(&dir).len(), kept.len() + 1, "{what}: and nothing else appeared");
        } else {
            assert!(listing(&dir).is_empty(), "{what}: nothing appeared");
        }
    }
}

// spec: DATA-050
#[test]
fn data_050_a_scan_of_a_folder_that_is_gone_leaves_the_index_as_it_is() {
    // the break: `Vault::rescan` without its `place::check` before `merge`
    let (dir, root, mut vault, _tree) = open_vault("scan");
    let files = vault.files.len();
    std::fs::rename(&root, dir.join("elsewhere")).unwrap();
    assert!(vault.rescan().is_empty());
    assert_eq!(vault.files.len(), files, "an unmounted vault is no vault with every note deleted");
}

// spec: DATA-050, SYNC-031
#[test]
fn data_050_the_id_of_the_local_history_makes_nothing_in_a_folder_that_is_gone() {
    // the break: `TreeGuard::covers` without its look: `write_id` then makes `.shale` and a new ID
    let (dir, root, _vault, tree) = open_vault("history-id");
    drop(tree);
    std::fs::rename(&root, dir.join("elsewhere")).unwrap();
    let history = dir.join("history");
    assert!(crate::git::history::ensure_vault_id(&root).is_err());
    assert!(crate::git::history::local_git_dir(&root, &history).is_err());
    assert!(!root.exists() && !history.exists(), "no folder, no ID and no repository");
}

// spec: DATA-050
#[test]
fn data_050_folders_are_made_below_a_root_and_never_the_root() {
    // the break: `make_dirs_in` without its look at the root
    let dir = TestDir::new("place-dirs");
    let root = dir.join("vault");
    assert!(crate::fsutil::make_dirs_in(&root, &root.join("a")).is_err() && !root.exists());
    std::fs::create_dir(&root).unwrap();
    crate::fsutil::make_dirs_in(&root, &root.join("a").join("b")).unwrap();
    crate::fsutil::make_dirs_in(&root, &root.join("a").join("b")).unwrap();
    assert!(root.join("a").join("b").is_dir());
    assert!(crate::fsutil::make_dirs_in(&root, &dir.join("outside")).is_err() && !dir.join("outside").exists());
}

// spec: VAULT-001, DATA-050
#[test]
fn vault_001_the_program_opens_a_vault_that_is_there_and_makes_none() {
    // the break: `open_existing` calling `fs::create_dir_all(root)`
    let dir = TestDir::new("place-open");
    let root = dir.join("vault");
    let Err(refused) = Vault::open_existing(&root) else { panic!("a vault that is not there was opened") };
    assert!(refused.kind() == io::ErrorKind::NotFound && !root.exists(), "{refused}");
}

// spec: DATA-050, VAULT-001
#[test]
fn data_050_a_folder_that_goes_while_it_is_read_is_no_empty_vault() {
    // the break: `open_existing` without its `place::check` after the scan
    let (_dir, root, _vault, _tree) = open_vault("open-scan");
    crate::vault::AFTER_SCAN.with(|hook| hook.set(Some(|root: &Path| std::fs::remove_dir_all(root).unwrap())));
    let Err(refused) = Vault::open_existing(&root) else { panic!("a vault that went while it was read was opened") };
    assert!(is_gone(&refused) && !root.exists(), "{refused}");
}

// spec: DATA-050
#[cfg(unix)]
#[test]
fn data_050_the_state_of_a_vault_whose_shale_folder_is_a_link_is_still_saved() {
    // the break: `make_state_dirs` without its early return for a folder that is there
    let dir = TestDir::new("place-state-link");
    let (root, kept) = (dir.join("vault"), dir.join("kept"));
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(&kept).unwrap();
    std::os::unix::fs::symlink(&kept, root.join(".shale")).unwrap();
    crate::fsutil::make_state_dirs(&root.join(".shale")).unwrap();
}

const ID: &str = "0123456789abcdef0123456789abcdef";

fn write_id(root: &Path, id: &str) {
    std::fs::create_dir_all(root.join(".shale")).unwrap();
    std::fs::write(root.join(".shale").join("history-id"), id).unwrap();
}

/// A vault with a note, noted as the open one, with `id` as its vault ID.
fn noted(tag: &str, id: Option<&str>) -> (TestDir, PathBuf) {
    let dir = TestDir::new(&format!("place-{tag}"));
    let root = dir.join("vault");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("N.md"), "old\n").unwrap();
    if let Some(id) = id {
        write_id(&root, id);
    }
    note(&root);
    (dir, root)
}

/// Move the vault away (it stays, so its number is not given to another folder) and put a folder with its note in its place.
fn replace(dir: &TestDir, root: &Path, away: &str) {
    std::fs::rename(root, dir.join(away)).unwrap();
    std::fs::create_dir(root).unwrap();
    std::fs::write(root.join("N.md"), "old\n").unwrap();
}

fn refusal(root: &Path) -> io::Error {
    let refused = check(root).unwrap_err();
    assert!(is_gone(&refused) && refused.to_string().contains(&root.display().to_string()), "{refused}");
    refused
}

// spec: DATA-050
#[test]
fn data_050_the_noted_folder_is_passed_with_one_look() {
    // the break: `compare` without its early return for the same number
    let (_dir, root) = noted("equal", Some(ID));
    let (looked, slow) = (looks(), slow_looks());
    check(&root).unwrap();
    assert_eq!((looks() - looked, slow_looks() - slow), (1, 0));
}

// spec: DATA-050
#[test]
fn data_050_the_vault_id_decides_about_another_folder() {
    // the break: `is_the_vault` going on to the mount rule, or returning true, when the noted ID does not match
    let (dir, root) = noted("id", Some(ID));
    replace(&dir, &root, "first");
    refusal(&root);
    assert_eq!(replaced(&root), Some(false), "another folder, not a gone one");
    let slow = slow_looks();
    refusal(&root);
    assert_eq!(slow_looks(), slow, "the same refused folder is not read again");

    for (away, id) in [("second", "fedcba9876543210fedcba9876543210"), ("third", "not an id")] {
        replace(&dir, &root, away);
        write_id(&root, id);
        refusal(&root);
    }
    replace(&dir, &root, "fourth");
    std::fs::create_dir_all(root.join(".shale").join("history-id")).unwrap();
    refusal(&root);

    replace(&dir, &root, "fifth");
    write_id(&root, ID);
    check(&root).unwrap();
    assert!(!was_refused(&root) && replaced(&root).is_none());
    let slow = slow_looks();
    check(&root).unwrap();
    assert_eq!(slow_looks(), slow, "its number is noted now");
}

// spec: DATA-050
#[test]
fn data_050_an_empty_folder_in_the_place_is_refused_until_the_vault_is_back_or_noted() {
    // the break: `check` asking only for a folder
    let (dir, root) = noted("empty", None);
    std::fs::rename(&root, dir.join("elsewhere")).unwrap();
    refusal(&root);
    assert_eq!(replaced(&root), None, "gone");
    std::fs::create_dir(&root).unwrap();
    refusal(&root);
    assert_eq!(replaced(&root), Some(true));
    std::fs::remove_dir(&root).unwrap();
    std::fs::rename(dir.join("elsewhere"), &root).unwrap();
    check(&root).unwrap();

    replace(&dir, &root, "again");
    refusal(&root);
    note(&root);
    check(&root).unwrap();
    replace(&dir, &root, "once-more");
    forget(&root);
    check(&root).unwrap();
}

// spec: DATA-050
#[test]
fn data_050_an_id_made_after_the_open_counts_when_a_scan_has_seen_it() {
    // the break: `seen` without its `place.id = Some(id)`
    let (dir, root) = noted("seen", None);
    write_id(&root, ID);
    seen(&root);
    replace(&dir, &root, "elsewhere");
    write_id(&root, ID);
    check(&root).unwrap();
}

// spec: DATA-050
#[test]
fn data_050_without_an_id_only_an_unstable_file_system_with_a_known_note_passes() {
    // the break: `same_mount` without one of its three conditions
    let dir = TestDir::new("place-mount");
    std::fs::write(dir.join("N.md"), "old\n").unwrap();
    let share = (PathBuf::from("share"), "nfs4".to_string());
    let noted = Place { identity: Some("1".into()), id: VaultId::Missing, unstable: Some(share.clone()), known: vec![PathBuf::from("N.md")] };
    assert!(same_mount(&noted, Some(&share), &dir));
    assert!(!same_mount(&noted, Some(&(share.0.clone(), "cifs".to_string())), &dir), "another kind");
    assert!(!same_mount(&noted, None, &dir), "no mount there any more");
    assert!(!same_mount(&Place { unstable: None, ..noted.clone() }, None, &dir), "a stable file system");
    std::fs::remove_file(dir.join("N.md")).unwrap();
    assert!(!same_mount(&noted, Some(&share), &dir), "no known note");
}

// spec: DATA-050
#[test]
fn data_050_network_fuse_and_fat_are_the_unstable_file_systems() {
    // the break: `unstable_mount` without its FAT list, or taking every mount
    let at = Path::new("/mnt/share/vault");
    let with = |fs: &str| {
        let mut inputs = Inputs::none(detect::Os::Linux);
        inputs.mountinfo = Some(format!("36 35 0:32 / /mnt/share rw - {fs} source rw\n"));
        unstable_mount(at, &inputs)
    };
    for fs in ["nfs4", "cifs", "fuse.sshfs", "vfat", "exfat"] {
        assert_eq!(with(fs), Some((PathBuf::from("/mnt/share"), fs.to_string())), "{fs}");
    }
    assert_eq!(with("ext4"), None);
    assert_eq!(unstable_mount(at, &Inputs::none(detect::Os::Linux)), None, "an unreadable mount table is no pass");
}

// spec: DATA-050, VAULT-001
#[test]
fn data_050_a_background_open_refuses_a_replaced_folder_and_the_window_takes_it() {
    // the break: `open_existing` without its `place::check`, or `read_folder` asking it
    let (dir, root) = noted("open", Some(ID));
    replace(&dir, &root, "elsewhere");
    let Err(refused) = Vault::open_existing(&root) else { panic!("a replaced vault was opened in the background") };
    assert!(is_gone(&refused), "{refused}");
    let chosen = Vault::open_chosen(&root).unwrap();
    assert_eq!(chosen.files.len(), 1, "what the person chose is read");
}

// spec: DATA-050, SYNC-031
#[test]
fn data_050_the_id_of_the_local_history_makes_nothing_in_an_empty_folder_in_its_place() {
    // the break: `TreeGuard::covers` without its look: `write_id` then makes `.shale` and a new ID
    let (dir, root) = noted("history-empty", Some(ID));
    std::fs::rename(&root, dir.join("elsewhere")).unwrap();
    std::fs::create_dir(&root).unwrap();
    let history = dir.join("history");
    assert!(crate::git::history::ensure_vault_id(&root).is_err());
    assert!(crate::git::history::local_git_dir(&root, &history).is_err());
    assert!(listing(&root).is_empty() && !history.exists(), "no folder, no ID and no repository");
    std::fs::remove_dir(&root).unwrap();
    std::fs::rename(dir.join("elsewhere"), &root).unwrap();
    assert_eq!(crate::git::history::vault_id(&root).as_deref(), Some(ID));
}

// spec: DATA-050
#[test]
fn data_050_a_scan_reads_a_refused_folder_again_and_the_writers_do_not() {
    // the break: `check_again` taking the kept answer
    let (dir, root) = noted("again", Some(ID));
    replace(&dir, &root, "elsewhere");
    let id_file = root.join(".shale").join("history-id");
    std::fs::create_dir_all(&id_file).unwrap();
    refusal(&root);
    // (the ID is readable again, inside `.shale`: the folder of the vault has its number and time as before)
    std::fs::remove_dir(&id_file).unwrap();
    std::fs::write(&id_file, ID).unwrap();
    refusal(&root);
    assert!(was_refused(&root));
    check_again(&root).unwrap();
    check(&root).unwrap();
}

// spec: DATA-050
#[test]
fn data_050_an_id_that_cannot_be_read_is_not_noted_as_none() {
    // the break: `read_id` answering `Missing` for what it cannot read
    let dir = TestDir::new("place-unreadable");
    let root = dir.join("vault");
    std::fs::create_dir_all(root.join(".shale").join("history-id")).unwrap();
    assert_eq!(look(&root).id, VaultId::Unreadable);
    note(&root);
    std::fs::remove_dir(root.join(".shale").join("history-id")).unwrap();
    write_id(&root, ID);
    seen(&root);
    std::fs::rename(&root, dir.join("elsewhere")).unwrap();
    write_id(&root, ID);
    check(&root).unwrap();
}

// spec: DATA-050
#[test]
fn data_050_a_write_path_and_an_export_ask_about_the_noted_folder_only() {
    // the break: `write_path` without `place::check_noted`, or `ExportPlace::of` without `tree.covers`
    let (dir, root, _vault, tree) = open_vault("noted-paths");
    note(&root);
    let new = dir.join("not-there");
    assert!(crate::vault::write_path(&new, &new.join("a.md")).is_ok(), "a folder that is not noted and does not exist yet");

    std::fs::rename(&root, dir.join("elsewhere")).unwrap();
    std::fs::create_dir(&root).unwrap();
    let e = crate::vault::write_path(&root, &root.join("a.md")).unwrap_err();
    assert!(is_gone(&e), "{e}");
    assert!(is_gone(&crate::vault::abs_checked_in(&root, Path::new("a.md")).unwrap_err()));
    let file = root.join("exports").join("N.html");
    assert!(crate::vault::ExportPlace::of(&root, &file, Some(&tree)).is_err());
    assert!(listing(&root).is_empty(), "nothing is made in the empty folder");
}
