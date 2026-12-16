//! `.gitattributes` and `.gitignore` of a vault, changed by Shale while another program saves the file (DATA-032, #1433): the change replaces the file only if it
//! still holds the bytes that were read, else the other program's version stays and the change is made on it. The other program's save is made with the fault
//! hooks of `shale-fsio` (per thread) in the moment between the read and the replace.

use super::lfs;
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
        lfs::refresh_block(&d).unwrap();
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
    let e = lfs::refresh_block(&d).unwrap_err();
    drop(armed);
    assert!(e.contains("nothing was written"), "{e}");
    assert_eq!(fs::read_to_string(&file).unwrap(), format!("{old}# saved {}\n", NOTE_TRIES - 1));
    // deleted between the read and the replace: an error, not made again
    fs::write(&file, &old).unwrap();
    // the break: in `edit_attributes` answer the `NotFound` of the replace with `continue` (the next try reads no file and makes it)
    let armed = their_moments(&file, &[None], false, 0);
    let e = lfs::refresh_block(&d).unwrap_err();
    drop(armed);
    assert!(e.contains("deleted meanwhile"), "{e}");
    assert!(!file.exists());
    assert!(hidden_in(&d).is_empty());
}
