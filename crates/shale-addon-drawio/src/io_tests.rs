//! The only two places of the helper that touch a file: the safe read of the diagram (`input.rs`) and the new files of the output folder (`output.rs`).
//! A link, a FIFO, a name with a separator, a file that is too large and a name that is taken are refused, and what is refused is never changed.

use crate::input::{is_plain_name, read_input};
use crate::output::{check_folder, has_content, write_new};
use std::fs;
use test_dir::TestDir;

// spec: DIO-090
#[test]
fn dio_090_a_plain_file_of_the_folder_is_read_and_nothing_else_is() {
    let d = TestDir::new("drawio-input-plain");
    fs::write(d.join("diagram.drawio"), b"<mxfile/>").unwrap();
    assert_eq!(read_input(&d, "diagram.drawio", 100), Ok(b"<mxfile/>".to_vec()));
    let long = "x".repeat(129);
    for bad in ["", ".", "..", "../diagram.drawio", "a/b", "a\\b", "c:x", "bad\nname", long.as_str()] {
        assert!(!is_plain_name(bad), "{bad:?}");
        assert!(read_input(&d, bad, 100).is_err(), "{bad:?}");
    }
    assert!(is_plain_name("Plan 1.drawio.png"));
    assert!(read_input(&d, "missing.drawio", 100).is_err());
    // a folder in the place of the file is no file
    fs::create_dir(d.join("folder.drawio")).unwrap();
    assert!(read_input(&d, "folder.drawio", 100).is_err());
}

// spec: DIO-090
#[test]
fn dio_090_a_file_over_the_limit_is_refused_by_its_size_and_the_read_stops_at_the_limit() {
    let d = TestDir::new("drawio-input-large");
    fs::write(d.join("a.drawio"), vec![b'x'; 11]).unwrap();
    let why = read_input(&d, "a.drawio", 10).unwrap_err();
    assert!(why.contains("larger than"), "{why}");
    assert_eq!(read_input(&d, "a.drawio", 11).map(|b| b.len()), Ok(11), "the limit itself is allowed");
    assert_eq!(read_input(&d, "a.drawio", 12).map(|b| b.len()), Ok(11));
}

// spec: DIO-090, DIO-094
#[cfg(unix)]
#[test]
fn dio_090_a_link_and_a_folder_that_is_a_link_are_not_followed() {
    let d = TestDir::new("drawio-input-link");
    let outside = TestDir::new("drawio-input-outside");
    fs::write(outside.join("secret.drawio"), b"a person's file").unwrap();
    std::os::unix::fs::symlink(outside.join("secret.drawio"), d.join("diagram.drawio")).unwrap();
    assert!(read_input(&d, "diagram.drawio", 100).is_err(), "a link to a file");
    std::os::unix::fs::symlink(&*outside, d.join("linked")).unwrap();
    assert!(read_input(&d.join("linked"), "secret.drawio", 100).is_err(), "a folder that is a link");
    assert_eq!(read_input(&outside, "secret.drawio", 100), Ok(b"a person's file".to_vec()));
    assert_eq!(fs::read(outside.join("secret.drawio")).unwrap(), b"a person's file");
}

// spec: DIO-090
#[cfg(unix)]
#[test]
fn dio_090_a_fifo_in_the_place_of_the_file_is_refused_and_does_not_block() {
    use std::os::unix::ffi::OsStrExt;
    let d = TestDir::new("drawio-input-fifo");
    let path = std::ffi::CString::new(d.join("diagram.drawio").as_os_str().as_bytes()).unwrap();
    // SAFETY: `path` is a NUL-terminated string that lives through the call.
    assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
    let why = read_input(&d, "diagram.drawio", 100).unwrap_err();
    assert!(why.contains("not a plain file") || why.contains("cannot be opened"), "{why}");
}

// spec: DIO-091, DIO-094
#[test]
fn dio_091_a_new_file_is_made_once_and_a_name_that_is_taken_is_never_replaced() {
    let d = TestDir::new("drawio-output-new");
    assert_eq!(check_folder(&d), Ok(()));
    assert!(check_folder(&d.join("nothing")).is_err());
    assert_eq!(write_new(&d, "page-1.json", b"one"), Ok(()));
    let why = write_new(&d, "page-1.json", b"two").unwrap_err();
    assert!(why.contains("already has a file"), "{why}");
    assert_eq!(fs::read(d.join("page-1.json")).unwrap(), b"one");
    assert!(has_content(&d, "page-1.json", b"one"));
    assert!(!has_content(&d, "page-1.json", b"on"), "a shorter content is another content");
    assert!(!has_content(&d, "page-1.json", b"two"));
    assert!(!has_content(&d, "missing.json", b""));
    let names: Vec<String> = fs::read_dir(&*d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["page-1.json"], "no temporary file is left");
}

// spec: DIO-091, DIO-094
#[test]
fn dio_091_a_name_with_a_separator_writes_nothing_outside_the_folder() {
    let d = TestDir::new("drawio-output-outside");
    let out = d.join("out");
    fs::create_dir(&out).unwrap();
    for bad in ["../escape.json", "a/b.json", "..", "a\\b.json", ""] {
        assert!(write_new(&out, bad, b"x").is_err(), "{bad:?}");
    }
    assert!(!d.join("escape.json").exists());
    assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
}

// spec: DIO-091, DIO-094
#[cfg(unix)]
#[test]
fn dio_091_a_link_in_the_place_of_a_new_file_is_not_followed_and_what_it_points_to_stays() {
    let d = TestDir::new("drawio-output-link");
    let outside = TestDir::new("drawio-output-link-target");
    fs::write(outside.join("precious.txt"), b"a person's file").unwrap();
    std::os::unix::fs::symlink(outside.join("precious.txt"), d.join("picture-1.png")).unwrap();
    assert!(write_new(&d, "picture-1.png", b"overwritten").is_err());
    assert_eq!(fs::read(outside.join("precious.txt")).unwrap(), b"a person's file");
    // a link is no picture that was written: it is not read back either
    assert!(!has_content(&d, "picture-1.png", b"a person's file"));
    // an output folder that is a link is no folder
    std::os::unix::fs::symlink(&*outside, d.join("linked")).unwrap();
    assert!(check_folder(&d.join("linked")).is_err());
}
