//! The input folder as hostile input (EXT-223, EXT-224): plain names, regular files, nothing outside.

use crate::folder::{plain_relative, Folder, ReadError};
use test_dir::TestDir;

fn folder_with(tag: &str, files: &[(&str, &[u8])]) -> (TestDir, Folder) {
    let d = TestDir::new(tag);
    for (name, bytes) in files {
        let path = name.split('/').fold(d.join("in"), |p, part| p.join(part));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    std::fs::create_dir_all(d.join("in")).unwrap();
    let folder = Folder::open(d.join("in").to_str().unwrap()).unwrap();
    (d, folder)
}

// spec: EXT-224
#[test]
fn ext_224_only_plain_relative_names_are_read() {
    for good in ["main.typ", "packages/preview/a/0.1.0/lib.typ", "fonts/A B.ttf"] {
        assert!(plain_relative(good), "{good}");
    }
    for bad in ["", "..", "../x", "a/../x", "/etc/passwd", "a//b", "a/./b", "a\\b", "c:x", "a/\u{7}b", "a/"] {
        assert!(!plain_relative(bad), "{bad:?}");
    }
}

// spec: EXT-224
#[test]
fn ext_224_a_file_is_read_inside_the_folder_and_a_name_outside_it_is_refused() {
    let (d, folder) = folder_with("typst-folder-read", &[("main.typ", b"hello"), ("sub/a.txt", b"deep")]);
    std::fs::write(d.join("secret.txt"), b"secret").unwrap();
    assert_eq!(folder.read("main.typ").unwrap(), b"hello");
    assert_eq!(folder.read("sub/a.txt").unwrap(), b"deep");
    assert_eq!(folder.read("missing.typ"), Err(ReadError::NotFound));
    for outside in ["../secret.txt", "/secret.txt", "sub/../../secret.txt"] {
        assert!(matches!(folder.read(outside), Err(ReadError::Refused(_))), "{outside}");
    }
    assert!(matches!(folder.read("sub"), Err(ReadError::Refused(_))), "a folder is not a file");
}

// spec: EXT-224
#[cfg(unix)]
#[test]
fn ext_224_a_link_is_not_followed_out_of_the_folder() {
    let (d, folder) = folder_with("typst-folder-link", &[("main.typ", b"x")]);
    std::fs::write(d.join("secret.txt"), b"secret").unwrap();
    std::os::unix::fs::symlink(d.join("secret.txt"), d.join("in").join("link.txt")).unwrap();
    std::os::unix::fs::symlink(d.path(), d.join("in").join("up")).unwrap();
    assert!(matches!(folder.read("link.txt"), Err(ReadError::Refused(_))));
    assert!(matches!(folder.read("up/secret.txt"), Err(ReadError::Refused(_))));
    assert!(folder.list(".").is_empty(), "a dot part is no plain name");
    assert!(folder.list("up").iter().all(|n| n != "up/secret.txt"), "a folder that is a link lists nothing it should not");
}

// spec: EXT-223
#[test]
fn ext_223_a_listing_has_the_regular_files_sorted_and_none_for_a_missing_folder() {
    let (_d, folder) = folder_with("typst-folder-list", &[("fonts/b.ttf", b"b"), ("fonts/a.otf", b"a"), ("fonts/inner/c.ttf", b"c")]);
    assert_eq!(folder.list("fonts"), ["fonts/a.otf", "fonts/b.ttf"]);
    assert!(folder.list("nothing").is_empty());
    assert!(folder.list("../in").is_empty());
}

// spec: EXT-224
#[test]
fn ext_224_a_folder_that_is_not_there_or_is_a_file_does_not_open() {
    let d = TestDir::new("typst-folder-open");
    std::fs::write(d.join("file"), b"x").unwrap();
    assert!(Folder::open(d.join("missing").to_str().unwrap()).is_err());
    assert!(Folder::open(d.join("file").to_str().unwrap()).is_err());
    assert!(Folder::open(d.path().to_str().unwrap()).is_ok());
}
