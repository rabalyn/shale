//! Taking back an import (EXT-147, IMP-035): only its own unchanged files and its own empty folders go, the rest stays and is named.

use super::{take_back, words, Put};
use std::fs;
use std::path::{Path, PathBuf};

/// The files and folders below `root`, with `/`, sorted.
fn tree(root: &Path) -> Vec<String> {
    let (mut out, mut todo) = (Vec::new(), vec![root.to_path_buf()]);
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(d).unwrap().flatten() {
            out.push(crate::vault::rel_to_string(e.path().strip_prefix(root).unwrap()));
            if e.path().is_dir() {
                todo.push(e.path());
            }
        }
    }
    out.sort();
    out
}

/// A vault with the folder `In` of an import: `A.md`, `sub/B.md`, and the folders it made.
fn import(tag: &str) -> (test_dir::TestDir, Vec<Put>, Vec<PathBuf>) {
    let d = test_dir::TestDir::new(tag);
    let sub = d.join("In").join("sub");
    fs::create_dir_all(&sub).unwrap();
    let files = [(d.join("In").join("A.md"), "one"), (sub.join("B.md"), "two")];
    let files = files.map(|(p, text)| {
        fs::write(&p, text).unwrap();
        Put::of_bytes(p, text.as_bytes())
    });
    let folders = vec![d.join("In"), sub];
    (d, files.to_vec(), folders)
}

// spec: EXT-147
#[test]
fn ext_147_an_import_nobody_touched_is_taken_back_whole() {
    let (d, files, folders) = import("take-back-whole");
    assert_eq!(take_back(&d, &files, &folders), Vec::<String>::new());
    assert_eq!(tree(&d), Vec::<String>::new());
    assert_eq!(words(&[], "nothing was imported"), "nothing was imported");
}

// spec: EXT-147, DATA-003
#[test]
fn ext_147_a_file_changed_or_added_meanwhile_stays_and_is_named() {
    let (d, files, folders) = import("take-back-changed");
    fs::write(d.join("In").join("sub").join("B.md"), "two and the words of a person").unwrap();
    fs::write(d.join("In").join("Mine.md"), "a note of a person").unwrap();
    // the break: `remove_dir_all` of the folder
    let left = take_back(&d, &files, &folders);
    assert_eq!(left, ["In/sub/B.md", "In/Mine.md"]);
    assert_eq!(tree(&d), ["In", "In/Mine.md", "In/sub", "In/sub/B.md"], "only the untouched file of the import is gone, and no file under a hidden name is left");
    assert_eq!(fs::read_to_string(d.join("In").join("sub").join("B.md")).unwrap(), "two and the words of a person");
    let said = words(&left, "nothing was imported");
    assert!(said.contains("In/sub/B.md, In/Mine.md") && !said.contains("nothing was imported"), "{said}");
}

// spec: EXT-147
#[test]
fn ext_147_a_file_moved_away_meanwhile_is_no_leftover_and_a_long_list_is_counted() {
    let (d, files, folders) = import("take-back-moved");
    fs::rename(d.join("In").join("A.md"), d.join("Kept.md")).unwrap();
    assert_eq!(take_back(&d, &files, &folders), Vec::<String>::new());
    assert_eq!(tree(&d), ["Kept.md"]);
    let many: Vec<String> = (0..8).map(|n| format!("{n}.md")).collect();
    assert!(words(&many, "").ends_with("0.md, 1.md, 2.md, 3.md, 4.md and 3 more"));
}

// spec: EXT-147, SEC-056
#[cfg(unix)]
#[test]
fn sec_056_nothing_is_removed_behind_a_link_that_took_the_place_of_a_folder() {
    let (d, files, folders) = import("take-back-link");
    let out = test_dir::TestDir::new("take-back-link-out");
    fs::rename(d.join("In").join("sub"), out.join("sub")).unwrap();
    std::os::unix::fs::symlink(out.join("sub"), d.join("In").join("sub")).unwrap();
    let left = take_back(&d, &files, &folders);
    assert_eq!(tree(&out), ["sub", "sub/B.md"], "the file behind the link stays");
    assert!(left.iter().any(|l| l.starts_with("In/sub/B.md")), "{left:?}");
}

// spec: DATA-064
#[test]
fn data_064_nothing_is_taken_back_below_a_drive_that_is_away() {
    // the break: `take_back` without its `refuse_write`
    let d = test_dir::TestDir::new("take-back-drive");
    crate::git::drives::testing::away_drive(&d, "Drive");
    // a file that somebody else wrote into the empty mount point
    let file = d.join("Drive").join("x.md");
    fs::write(&file, b"x").unwrap();
    let left = take_back(&d, &[Put::of_bytes(file.clone(), b"x")], &[d.join("Drive")]);
    assert!(!left.is_empty());
    assert_eq!(tree(&d), ["Drive", "Drive/x.md"].map(String::from), "{left:?}");
    assert_eq!(fs::read(file).unwrap(), b"x");
}
