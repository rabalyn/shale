//! The files of the export (`files.rs`): whole or not at all, and never over a file that is there (EXT-133, XWIKI-041, DATA-004, #1366).

use crate::files::*;
use crate::push::State;
use std::fs;
use std::path::Path;
use test_dir::TestDir;

/// The names in a folder, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

// spec: XWIKI-041, DATA-004
#[test]
fn xwiki_041_an_attachment_appears_whole_never_replaces_a_file_and_a_failed_copy_leaves_nothing() {
    let d = TestDir::new("xwiki-attachments");
    let input = d.path().join("in");
    let page = d.path().join("out").join("Space").join("Page");
    fs::create_dir_all(&input).unwrap();
    fs::create_dir_all(&page).unwrap();
    fs::write(input.join("1.bin"), b"the attachment bytes").unwrap();
    let input = input.to_str().unwrap();

    write_attachment(&page, input, "1.bin", "pic.png").unwrap();
    assert_eq!(fs::read(page.join("pic.png")).unwrap(), b"the attachment bytes");

    // a file that is there is never written over, and the answer says so
    fs::write(page.join("old.png"), b"old").unwrap();
    let e = write_attachment(&page, input, "1.bin", "old.png").unwrap_err();
    assert!(e.contains("there already"), "{e}");
    assert_eq!(fs::read(page.join("old.png")).unwrap(), b"old");

    // a copy that cannot be read leaves no file and no part of one
    assert!(write_attachment(&page, input, "9.bin", "gone.png").is_err());
    assert!(write_attachment(&page, input, "../1.bin", "gone.png").is_err(), "a name that is no plain name of the input folder");
    // a copy that fails after it has begun (the copy is a folder, which opens but cannot be read) leaves no part of a file either
    fs::create_dir(std::path::Path::new(input).join("adir")).unwrap();
    assert!(write_attachment(&page, input, "adir", "half.png").is_err());
    assert!(!page.join("half.png").exists(), "no part of an attachment");
    // (the target is a folder: the copy cannot be made, and the folder is as it was)
    fs::create_dir(page.join("folder")).unwrap();
    assert!(write_attachment(&page, input, "1.bin", "folder").is_err());
    assert_eq!(names(&page), vec!["folder", "old.png", "pic.png"], "no part of an attachment, no temporary file");
}

// spec: XWIKI-041, DATA-004, DATA-021
#[test]
fn xwiki_041_a_copy_that_fails_or_stops_half_way_leaves_no_attachment_and_a_crash_only_a_hidden_temporary_file() {
    use shale_fsio::fault::{self, Fault, Step};
    let d = TestDir::new("xwiki-attachments-faults");
    let input = d.path().join("in");
    let page = d.path().join("out").join("Page");
    fs::create_dir_all(&input).unwrap();
    fs::create_dir_all(&page).unwrap();
    fs::write(input.join("1.bin"), vec![7u8; 300_000]).unwrap();
    let input = input.to_str().unwrap();
    // every step of the copy fails in turn: no attachment and no temporary file (the error says it)
    for (step, fault) in [(Step::OpenTemp, Fault::Error), (Step::Write, Fault::NoSpace), (Step::ShortWrite, Fault::Error), (Step::SetMode, Fault::Error), (Step::SyncFile, Fault::Error), (Step::Rename, Fault::Error)] {
        let armed = fault::arm(step, 0, fault);
        let e = write_attachment(&page, input, "1.bin", "pic.png").unwrap_err();
        drop(armed);
        assert!(e.contains("pic.png could not be written"), "{step:?}: {e}");
        assert!(names(&page).is_empty(), "{step:?}: no part of an attachment, no temporary file: {:?}", names(&page));
    }
    // the process dies half way through the write: the attachment is not there, only a hidden temporary file
    let armed = fault::arm(Step::ShortWrite, 0, Fault::Crash);
    assert!(write_attachment(&page, input, "1.bin", "pic.png").is_err());
    drop(armed);
    let left = names(&page);
    assert!(!left.is_empty() && left.iter().all(|n| n.starts_with(".shale-tmp-")), "{left:?}");
    for n in left {
        fs::remove_file(page.join(n)).unwrap();
    }
    // a folder that cannot be synced afterwards is no failure: the attachment is whole
    let armed = fault::arm(Step::SyncDir, 0, Fault::Error);
    write_attachment(&page, input, "1.bin", "pic.png").unwrap();
    drop(armed);
    assert_eq!(fs::read(page.join("pic.png")).unwrap().len(), 300_000);
}

// spec: XWIKI-041, DATA-004
#[test]
fn xwiki_041_a_page_is_never_written_over_a_page() {
    let d = TestDir::new("xwiki-pages");
    let dir = d.path().join("Space").join("Page");
    write_page(&dir, "Title", "text").unwrap();
    // the file has the line end of a file; the text that is pushed has none (XWIKI-165)
    assert_eq!(fs::read_to_string(dir.join("WebHome.xwiki")).unwrap(), "Title\n\ntext\n");
    assert!(write_page(&dir, "Other", "other text").is_err());
    assert_eq!(fs::read_to_string(dir.join("WebHome.xwiki")).unwrap(), "Title\n\ntext\n");
    assert_eq!(names(&dir), vec!["WebHome.xwiki"]);
}

// spec: EXT-138, DATA-004
#[test]
fn ext_138_the_state_and_the_body_are_replaced_whole_and_leave_no_temporary_file() {
    let d = TestDir::new("xwiki-output");
    let output = d.path().to_str().unwrap();
    save_state(output, &State::default()).unwrap();
    save_state(output, &State::default()).unwrap();
    let body = write_body(output, "<page/>").unwrap();
    assert_eq!(fs::read_to_string(d.path().join(&body)).unwrap(), "<page/>");
    assert_eq!(read_state(d.path().join(STATE_NAME).to_str().unwrap()).unwrap(), State::default());
    assert_eq!(names(d.path()), vec![body, STATE_NAME.to_string()], "no temporary or part file");
    // an output folder that is not there is an error that names the file
    let e = save_state(d.path().join("missing").to_str().unwrap(), &State::default()).unwrap_err();
    assert!(e.contains(STATE_NAME), "{e}");
}
