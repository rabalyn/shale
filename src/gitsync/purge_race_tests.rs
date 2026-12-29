//! The scrub of the working tree when a device takes in a purge of the history (CHAT-449, CHAT-444, SYNC-128, DATA-003, #1432): a note is replaced only if it still
//! holds the bytes that were read, so a program that saves it in between loses nothing and the deleted text does not stay in it. The other program's save is made with
//! the fault hooks of `shale-fsio` (per thread) in the moment between the read and the replace.

use super::purge_sync_tests::{red, secret_note, NOTE, SECRET};
use crate::git::purge::scrub_tree;
use crate::git::tests::{read, write};
use crate::vault::race_tests::{hidden_in, saves, their_moments, Theirs};
use crate::vault::NOTE_TRIES;
use shale_fsio::fault::{self, Fault, Step};
use std::fs;
use std::path::{Path, PathBuf};

fn vault_with_note(tag: &str) -> (test_dir::TestDir, PathBuf) {
    let d = test_dir::TestDir::new(&format!("purge-race-{tag}"));
    write(&d, NOTE, &secret_note());
    let abs = d.join(NOTE);
    (d, abs)
}

/// What the person typed: the secret is still in the note.
fn typed(word: &str) -> String {
    secret_note().replace("hello", &format!("hello {word}"))
}

fn exchanges(d: &Path, plain: bool) -> bool {
    plain || shale_fsio::exchange_supported(d)
}

/// The conflict copies of the note, by text.
fn copies(d: &Path) -> Vec<String> {
    let dir = d.join(NOTE).parent().unwrap().to_path_buf();
    fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.contains("(conflict ")).map(|n| read(d, &format!("{}/{n}", Path::new(NOTE).parent().unwrap().display()))).collect()
}

// spec: CHAT-449, CHAT-444, DATA-003
#[test]
fn chat_449_a_note_that_the_person_saved_between_the_read_and_the_replace_loses_the_deleted_text_and_keeps_the_edit() {
    for plain in [false, true] {
        let (d, abs) = vault_with_note(&format!("save-{plain}"));
        if !exchanges(&d, plain) {
            continue;
        }
        // the break: in `scrub_once` replace the `replace_file_bytes(...)` call by `crate::fsutil::write_atomic_in(vault, &vault.join(rel), new.as_bytes())?` (the unchecked write): the person's edit
        // is overwritten, so the text lacks "edited by hand"
        let armed = their_moments(&abs, &[saves(&typed("edited by hand"))], plain, 0);
        scrub_tree(crate::git::TreeGuard::shared_test(), &d, &[red()]).unwrap();
        drop(armed);
        let now = read(&d, NOTE);
        assert!(now.contains("edited by hand") && now.contains("Message deleted") && !now.contains(SECRET), "plain {plain}: {now}");
        assert!(hidden_in(abs.parent().unwrap()).is_empty() && copies(&d).is_empty(), "plain {plain}");
    }
}

// spec: CHAT-449, SYNC-128, DATA-003
#[test]
fn chat_449_a_note_that_is_saved_at_every_try_is_an_error_so_that_nothing_is_committed_and_the_next_run_scrubs_it() {
    let (d, abs) = vault_with_note("tries");
    if !shale_fsio::exchange_supported(&d) {
        return;
    }
    let theirs: Vec<Theirs> = (0..NOTE_TRIES).map(|i| saves(&typed(&format!("saved {i}")))).collect();
    // the break: in `scrub_once` read `for _ in 0..1` (the error then comes too early: the last text is not theirs) or return `Ok(true)` after the loop (no error: `adopt` goes on and
    // commits the note with the deleted text in it)
    let armed = their_moments(&abs, &theirs, false, 0);
    let e = scrub_tree(crate::git::TreeGuard::shared_test(), &d, &[red()]).unwrap_err();
    drop(armed);
    assert!(e.to_string().contains("again and again") && e.to_string().contains(NOTE), "{e}");
    assert!(read(&d, NOTE).contains(SECRET), "the deleted text is still in the file, and the error says so");
    // the next run, no fault: the text goes, the person's last text stays
    scrub_tree(crate::git::TreeGuard::shared_test(), &d, &[red()]).unwrap();
    let now = read(&d, NOTE);
    assert!(now.contains(&format!("saved {}", NOTE_TRIES - 1)) && !now.contains(SECRET), "{now}");
}

// spec: CHAT-449, DATA-003
#[test]
fn chat_449_a_note_that_is_deleted_meanwhile_stays_deleted_and_is_no_error() {
    for plain in [false, true] {
        let (d, abs) = vault_with_note(&format!("gone-{plain}"));
        if !exchanges(&d, plain) {
            continue;
        }
        // the break: in `scrub_once` answer the `NotFound` of the replace with the unchecked write: the deleted note is back
        let armed = their_moments(&abs, &[None], plain, 0);
        scrub_tree(crate::git::TreeGuard::shared_test(), &d, &[red()]).unwrap();
        drop(armed);
        assert!(!abs.exists(), "plain {plain}");
        assert!(hidden_in(abs.parent().unwrap()).is_empty());
    }
}

// spec: CHAT-449, DATA-022, DATA-003
#[test]
fn chat_449_a_conflict_copy_that_the_replace_made_of_a_third_version_loses_the_deleted_text_too() {
    let (d, abs) = vault_with_note("copy");
    if !shale_fsio::exchange_supported(&d) {
        return;
    }
    let writer = |text: String| {
        let abs = abs.clone();
        Fault::Run(Box::new(move || fs::write(&abs, text).unwrap()))
    };
    // a third version comes out of the exchange: the replace keeps it as a conflict copy, and it holds the deleted text
    // the break: in `scrub_once` drop `todo.extend(copy)` (the copy keeps the text, and a commit takes it into the history)
    let armed = fault::arm(Step::Exchange, 0, writer(typed("theirs")));
    fault::also(Step::Exchange, 1, writer(typed("third")));
    scrub_tree(crate::git::TreeGuard::shared_test(), &d, &[red()]).unwrap();
    drop(armed);
    let now = read(&d, NOTE);
    assert!(now.contains("hello theirs") && !now.contains(SECRET), "{now}");
    let kept = copies(&d);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(kept[0].contains("hello third") && kept[0].contains("Message deleted") && !kept[0].contains(SECRET), "{}", kept[0]);
    assert!(hidden_in(abs.parent().unwrap()).is_empty());
}

// spec: CHAT-449, SEC-032
#[test]
fn chat_449_a_note_that_cannot_be_read_is_an_error_and_one_that_is_not_utf8_is_left_as_it_is() {
    let d = test_dir::TestDir::new("purge-race-unreadable");
    // a folder where the note should be: reading it fails with something else than "not found"
    // the break: in `scrub_once` answer every read error with `return Ok(true)` (as before #1432): the purged text may stay and nothing says so
    fs::create_dir_all(d.join(NOTE)).unwrap();
    assert!(scrub_tree(crate::git::TreeGuard::shared_test(), &d, &[red()]).is_err());
    fs::remove_dir(d.join(NOTE)).unwrap();
    // not text: not read as a note, left byte for byte and **reported** (CHAT-571), here and in the history
    let bytes: Vec<u8> = [&b"\xff\xfe"[..], secret_note().as_bytes()].concat();
    fs::write(d.join(NOTE), &bytes).unwrap();
    let mut remains = vec![];
    crate::git::purge::scrub_tree_report(crate::git::TreeGuard::shared_test(), &d, &[red()], &mut remains, &mut vec![], &Default::default()).unwrap();
    assert_eq!(fs::read(d.join(NOTE)).unwrap(), bytes);
    assert_eq!(remains.iter().map(|r| (r.versions, r.reason)).collect::<Vec<_>>(), vec![(1, crate::git::purge::Reason::Undecodable)]);
}
