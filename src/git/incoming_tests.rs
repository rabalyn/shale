//! The names of conflict copies (SYNC-121, SYNC-124), including names that differ only in case.

use super::incoming::conflict_siblings;
use std::fs;
use std::path::{Path, PathBuf};

// spec: SYNC-121, SYNC-128
#[test]
fn the_copies_of_a_file_are_found_whatever_the_stamp_and_the_case_and_never_the_file_itself() {
    let d = test_dir::TestDir::new("incoming-names");
    for name in ["Note.md", "Note (conflict 2026-11-14 1200).md", "Note (conflict 2026-11-15 0900 2).md", "NOTE (CONFLICT 2026-11-16 0800).MD", "Other (conflict 2026-11-14 1200).md", "Note (conflicted).md"] {
        fs::write(d.join(name), "x").unwrap();
    }
    let found = conflict_siblings(&d, Path::new("Note.md"));
    let names: Vec<String> = found.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    assert_eq!(names, vec!["NOTE (CONFLICT 2026-11-16 0800).MD", "Note (conflict 2026-11-14 1200).md", "Note (conflict 2026-11-15 0900 2).md"], "any stamp, any case; not the file, not another file's copy");
    // a copy of a copy: the file itself is no copy of itself, and only its own copies are found
    fs::write(d.join("Note (conflict 2026-11-14 1200) (conflict 2026-11-17 1000).md"), "y").unwrap();
    let of_copy = conflict_siblings(&d, Path::new("Note (conflict 2026-11-14 1200).md"));
    assert_eq!(of_copy, vec![PathBuf::from("Note (conflict 2026-11-14 1200) (conflict 2026-11-17 1000).md")]);
    // a file in a folder: the names carry the folder
    fs::create_dir_all(d.join("dir")).unwrap();
    fs::write(d.join("dir/C (conflict 2026-11-14 1200).md"), "z").unwrap();
    assert_eq!(conflict_siblings(&d, Path::new("dir/C.md")), vec![PathBuf::from("dir/C (conflict 2026-11-14 1200).md")]);
    assert!(conflict_siblings(&d, Path::new("nowhere/C.md")).is_empty());
}
