//! DATA-050: the undo histories while the folder of the vault is away, an empty folder or another vault stands at its place.

use super::disk::{self, file_of};
use super::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Every file and folder below `dir` (a folder with no bytes).
fn tree(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut all = BTreeMap::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path.clone());
                all.insert(path, None);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                all.insert(path, Some(bytes));
            }
        }
    }
    all
}

/// A noted vault, the histories of `notes` written in it (each with the steps to "two"), and the histories of the app on it.
fn vault(tag: &str, notes: &[&str]) -> (test_dir::TestDir, PathBuf, Histories) {
    let dir = test_dir::TestDir::new(tag);
    let root = dir.join("vault");
    std::fs::create_dir_all(root.join(".shale")).unwrap();
    crate::vault::place::note(&root);
    let mut all = Histories::default();
    all.open_vault(&root, 1000);
    for note in notes {
        let h = all.of(Path::new(note));
        h.checkpoint("one");
        h.checkpoint("two");
    }
    all.flush_all();
    (dir, root, all)
}

// spec: DATA-050, SEC-048
#[test]
fn data_050_no_undo_history_is_written_moved_or_removed_where_the_vault_is_not() {
    // the break: `disk::there` answering Ok for every path
    let [a, b, c] = ["a.md", "b.md", "c.md"].map(Path::new);
    for other_vault in [false, true] {
        let (dir, root, mut all) = vault("undo-away", &["a.md", "b.md"]);
        let mut beside = Histories::default();
        beside.open_vault(&root, 1000);
        beside.of(c).checkpoint("one");
        beside.of(c).checkpoint("two");
        beside.flush_all();
        let of_c = std::fs::read(file_of(&root, c)).unwrap();

        let elsewhere = dir.join("elsewhere");
        std::fs::rename(&root, &elsewhere).unwrap();
        std::fs::create_dir(&root).unwrap();
        if other_vault {
            std::fs::create_dir_all(root.join(".shale").join("undo")).unwrap();
            for note in [a, b, c] {
                std::fs::write(file_of(&root, note), &of_c).unwrap();
            }
        }
        let there = tree(&root);

        all.of(a).checkpoint("three");
        let h = all.of(b);
        h.undo.clear();
        h.touch();
        all.flush_all();
        all.moved(|p| (p == c).then(|| PathBuf::from("d.md")));
        all.forget_note(c);
        assert!(disk::prune_files(&root, 2000, None).is_err() && disk::clear_files(&root).is_err());
        assert_eq!(tree(&root), there, "other vault: {other_vault}");
        assert!(all.take_problems().is_empty(), "the window tells once that the vault is gone, no message for each history");

        std::fs::remove_dir_all(&root).unwrap();
        std::fs::rename(&elsewhere, &root).unwrap();
        all.flush_all();
        assert_eq!(disk::read(&root, a, 1000, None).0.steps(), (2, 0), "written when the vault is back");
        assert!(!file_of(&root, b).exists(), "and removed when the vault is back");
        crate::vault::place::forget(&root);
    }
}

// spec: DATA-050
#[test]
fn data_050_a_history_first_asked_for_while_the_vault_is_away_is_read_before_it_is_written() {
    // the break: `disk::read` without its look with `there` (the history of the empty folder, which is empty, replaces the file)
    let a = Path::new("a.md");
    let (dir, root, mut all) = vault("undo-unread", &["a.md"]);
    all.open_vault(&root, 1000);
    let elsewhere = dir.join("elsewhere");
    std::fs::rename(&root, &elsewhere).unwrap();
    std::fs::create_dir(&root).unwrap();

    let h = all.of(a);
    h.checkpoint("two");
    h.checkpoint("three");
    all.flush_all();
    assert!(tree(&root).is_empty());

    std::fs::remove_dir(&root).unwrap();
    std::fs::rename(&elsewhere, &root).unwrap();
    all.flush_all();
    let (mut read, _) = disk::read(&root, a, 1000, None);
    assert_eq!(read.steps(), (2, 0), "the step of the file and the one made meanwhile");
    let mut text = String::from("three");
    read.undo(&mut text);
    read.undo(&mut text);
    assert_eq!(text, "one");
    crate::vault::place::forget(&root);
}
