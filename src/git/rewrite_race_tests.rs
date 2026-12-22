//! `.gitattributes` and `.gitignore` of a vault, changed by Shale while another program saves the file (DATA-032, #1433): the change replaces the file only if it
//! still holds the bytes that were read, else the other program's version stays and the change is made on it. The other program's save is made with the fault
//! hooks of `shale-fsio` (per thread) in the moment between the read and the replace.

use super::{ignore, lfs};
use crate::vault::race_tests::{hidden_in, saves, their_moments, Theirs};
use crate::vault::NOTE_TRIES;
use std::fs;

fn exchanges(d: &std::path::Path, plain: bool) -> bool {
    plain || shale_fsio::exchange_supported(d)
}

// spec: DATA-032, SYNC-098
#[test]
fn data_032_the_block_of_an_older_shale_is_brought_up_to_date_on_the_text_that_another_program_saved_meanwhile() {
    for plain in [false, true] {
        let d = test_dir::TestDir::new(&format!("attr-race-block-{plain}"));
        if !exchanges(&d, plain) {
            continue;
        }
        let file = d.join(".gitattributes");
        let old = lfs::with_block("# mine\n", lfs::Routes::Site).unwrap();
        fs::write(&file, &old).unwrap();
        let theirs = format!("{old}# theirs\n*.txt text\n");
        // the break: in `edit_attributes` replace the `write_file_bytes(...)` call by `crate::fsutil::write_atomic_in(vault, &vault.join(ATTRIBUTES), new.as_bytes())?` (answer `Written`, the unchecked write): their lines are gone
        let armed = their_moments(&file, &[saves(&theirs)], plain, 0);
        lfs::refresh_block(&crate::git::TreeLock::default().hold(), &d).unwrap();
        drop(armed);
        let now = fs::read_to_string(&file).unwrap();
        assert!(now.ends_with("# theirs\n*.txt text\n"), "their lines stay, plain {plain}: {now}");
        assert!(now.contains("*.png filter=lfs"), "the block is current: {now}");
        assert!(hidden_in(&d).is_empty());
    }
}

// spec: DATA-032, SYNC-098
#[test]
fn data_032_gitattributes_that_is_saved_at_every_try_is_left_as_saved_and_the_error_says_nothing_was_written_and_one_that_is_deleted_is_not_made_again() {
    let d = test_dir::TestDir::new("attr-race-tries");
    if !exchanges(&d, false) {
        return;
    }
    let file = d.join(".gitattributes");
    let old = lfs::with_block("", lfs::Routes::Site).unwrap();
    fs::write(&file, &old).unwrap();
    let theirs: Vec<Theirs> = (0..NOTE_TRIES).map(|i| saves(&format!("{old}# saved {i}\n"))).collect();
    // the break: in `edit_attributes` read `for _ in 0..1` (one try), or end the function with `Ok(())` after the loop
    let armed = their_moments(&file, &theirs, false, 0);
    let e = lfs::refresh_block(&crate::git::TreeLock::default().hold(), &d).unwrap_err();
    drop(armed);
    assert!(e.contains("nothing was written"), "{e}");
    assert_eq!(fs::read_to_string(&file).unwrap(), format!("{old}# saved {}\n", NOTE_TRIES - 1));
    // deleted between the read and the replace: an error, not made again
    fs::write(&file, &old).unwrap();
    // the break: in `edit_attributes` answer the `NotFound` of the replace with `continue` (the next try reads no file and makes it)
    let armed = their_moments(&file, &[None], false, 0);
    let e = lfs::refresh_block(&crate::git::TreeLock::default().hold(), &d).unwrap_err();
    drop(armed);
    assert!(e.contains("deleted meanwhile"), "{e}");
    assert!(!file.exists());
    assert!(hidden_in(&d).is_empty());
}

// spec: DATA-032, SYNC-089
#[test]
fn data_032_a_gitignore_that_another_program_saves_meanwhile_keeps_its_lines_and_the_change_is_made_on_them() {
    for plain in [false, true] {
        let d = test_dir::TestDir::new(&format!("ignore-race-{plain}"));
        if !exchanges(&d, plain) {
            continue;
        }
        let file = d.join(ignore::FILE);
        fs::write(&file, "# mine\n*.log\n").unwrap();
        // the break: in `ignore::edit` replace the `replace_checked(...)` call by `crate::fsutil::write_atomic_in(vault, &vault.join(FILE), new.as_bytes())` (answer `Written`, the unchecked write): their line is gone and `runs` is 1
        let armed = their_moments(&file, &[saves("# mine\n*.log\n*.tmp\n")], plain, 0);
        let mut runs = 0;
        ignore::edit(crate::git::TreeGuard::shared_test(), &d, |doc| {
            runs += 1;
            doc.add_own("by-hand/")?;
            Ok(None)
        })
        .unwrap();
        drop(armed);
        assert_eq!(runs, 2, "the change is made again on the new text");
        assert_eq!(fs::read_to_string(&file).unwrap(), "# mine\n*.log\n*.tmp\nby-hand/\n", "plain {plain}");
        assert!(hidden_in(&d).is_empty());
    }
}

// spec: DATA-032, SYNC-089
#[test]
fn data_032_a_gitignore_that_is_saved_at_every_try_is_left_as_saved_and_one_that_is_deleted_is_not_made_again() {
    let d = test_dir::TestDir::new("ignore-race-tries");
    if !exchanges(&d, false) {
        return;
    }
    let file = d.join(ignore::FILE);
    fs::write(&file, "*.log\n").unwrap();
    let theirs: Vec<Theirs> = (0..NOTE_TRIES).map(|i| saves(&format!("saved {i}\n"))).collect();
    // the break: in `ignore::edit` read `for _ in 0..1` (one try), or end the function with `Ok(None)` after the loop
    let armed = their_moments(&file, &theirs, false, 0);
    let e = ignore::edit(crate::git::TreeGuard::shared_test(), &d, |doc| doc.add_own("a/").map(|_| None)).unwrap_err();
    drop(armed);
    assert!(e.contains("Nothing was saved"), "{e}");
    assert_eq!(fs::read_to_string(&file).unwrap(), format!("saved {}\n", NOTE_TRIES - 1));
    fs::write(&file, "*.log\n").unwrap();
    // the break: in `ignore::replace_checked` do not map the `NotFound` of a replace (the error then says "could not be saved"), or write with `write_file_bytes(vault, FILE, None, ...)` (made again)
    let armed = their_moments(&file, &[None], false, 0);
    let e = ignore::edit(crate::git::TreeGuard::shared_test(), &d, |doc| doc.add_own("a/").map(|_| None)).unwrap_err();
    drop(armed);
    assert!(e.contains("deleted by another program"), "{e}");
    assert!(!file.exists() && hidden_in(&d).is_empty());
}

// spec: DATA-032, SYNC-090
#[test]
fn data_032_the_raw_editor_does_not_save_over_a_file_that_was_changed_while_it_was_open() {
    let d = test_dir::TestDir::new("ignore-raw-changed");
    let file = d.join(ignore::FILE);
    fs::write(&file, "opened\n").unwrap();
    // a plain edit by another program between opening and saving: no fault needed
    fs::write(&file, "opened\nother program\n").unwrap();
    // the break: in `write_raw` delete the `if now != opened { return Err(...) }` check: the text of the editor replaces theirs
    let e = ignore::write_raw(crate::git::TreeGuard::shared_test(), &d, "opened\n", "my text\n").unwrap_err();
    assert!(e.contains("Nothing was saved") && e.contains("open it again"), "{e}");
    assert_eq!(fs::read_to_string(&file).unwrap(), "opened\nother program\n");
    // not changed: saved
    ignore::write_raw(crate::git::TreeGuard::shared_test(), &d, "opened\nother program\n", "my text\n").unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "my text\n");
    // the file was deleted: it held text when the editor was opened, so the save is refused and nothing is made
    fs::remove_file(&file).unwrap();
    assert!(ignore::write_raw(crate::git::TreeGuard::shared_test(), &d, "my text\n", "again\n").is_err());
    assert!(!file.exists());
}

// spec: DATA-032, SYNC-090
#[test]
fn data_032_the_raw_editor_save_that_is_overtaken_between_the_read_and_the_replace_writes_nothing() {
    for plain in [false, true] {
        let d = test_dir::TestDir::new(&format!("ignore-raw-race-{plain}"));
        if !exchanges(&d, plain) {
            continue;
        }
        let file = d.join(ignore::FILE);
        fs::write(&file, "opened\n").unwrap();
        // the break: in `write_raw` answer `BytesWrite::Changed` with `Ok(())` (or replace with the unchecked `write_atomic_in`): their text is gone or the error is missing
        let armed = their_moments(&file, &[saves("opened\ntheirs\n")], plain, 0);
        let e = ignore::write_raw(crate::git::TreeGuard::shared_test(), &d, "opened\n", "my text\n").unwrap_err();
        drop(armed);
        assert!(e.contains("Nothing was saved"), "{e}");
        assert_eq!(fs::read_to_string(&file).unwrap(), "opened\ntheirs\n", "plain {plain}");
        assert!(hidden_in(&d).is_empty());
    }
}
