//! A file with git's conflict markers that a crash left, put away while another program saves it (SYNC-124, DATA-003, #1432): `restore_marker_files` replaces the
//! file with `HEAD`'s text only while it still holds the text it shelved. The other program's save is made with the fault hooks of `shale-fsio` (per thread) in the
//! moment between the read and the replace.

use super::incoming::restore_marker_files;
use super::tests::{read, write, Env, STAMP};
use crate::vault::race_tests::{saves, their_moments, Theirs};
use crate::vault::NOTE_TRIES;
use std::fs;
use std::path::{Path, PathBuf};

const MARKED: &str = "<<<<<<< HEAD\none\n=======\ntwo\n>>>>>>> origin/main\n";

/// A repository whose `Note.md` is committed as `one\ntwo\n`, and holds git's markers now.
fn marked(env: &Env, name: &str) -> PathBuf {
    let v = env.folder(name);
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Note.md", "one\ntwo\n");
    env.git(&v, &["add", "-A"]);
    env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", "c"]);
    write(&v, "Note.md", MARKED);
    v
}

fn marked_text(n: usize) -> String {
    format!("<<<<<<< HEAD\nsaved {n}\n=======\nother {n}\n>>>>>>> origin/main\n")
}

fn shelved_texts(shelved: &[PathBuf]) -> Vec<String> {
    let mut texts: Vec<String> = shelved.iter().map(|p| fs::read_to_string(p).unwrap()).collect();
    texts.sort();
    texts
}

fn exchanges(v: &Path, plain: bool) -> bool {
    plain || shale_fsio::exchange_supported(v)
}

// spec: SYNC-124, DATA-003
#[test]
fn sync_124_a_text_with_markers_saved_between_the_read_and_the_replace_is_shelved_too_and_the_file_gets_the_commits_text() {
    for plain in [false, true] {
        let env = Env::new(&format!("marker-race-{plain}"));
        let v = marked(&env, "v");
        if !exchanges(&v, plain) {
            continue;
        }
        // (plain: the shelved file is written first, so the replace is the second read-back)
        // the break: in `restore_marked` write `head` with `crate::fsutil::write_atomic_in(vault, &vault.join(rel), head)` (the unchecked write): the second text is never shelved
        let armed = their_moments(&v.join("Note.md"), &[saves(&marked_text(1))], plain, 1);
        let saved = restore_marker_files(crate::git::TreeGuard::shared_test(), &env.git, &v, STAMP).unwrap();
        drop(armed);
        assert_eq!(read(&v, "Note.md"), "one\ntwo\n", "plain {plain}");
        let mut want = vec![MARKED.to_string(), marked_text(1)];
        want.sort();
        assert_eq!(shelved_texts(&saved.shelved), want, "both texts are kept in the git folder, plain {plain}");
        assert!(saved.copies.is_empty());
    }
}

// spec: SYNC-124, DATA-003
#[test]
fn sync_124_a_file_that_the_person_resolved_meanwhile_is_left_alone_and_a_deleted_one_stays_deleted() {
    for plain in [false, true] {
        let env = Env::new(&format!("marker-settled-{plain}"));
        let v = marked(&env, "v");
        if !exchanges(&v, plain) {
            continue;
        }
        // the break: in `restore_marked` drop the `if !has_markers(&now) { return Ok(()) }` look (the next round replaces the person's text with the commit's)
        let armed = their_moments(&v.join("Note.md"), &[saves("one\ntwo, resolved by hand\n")], plain, 1);
        let saved = restore_marker_files(crate::git::TreeGuard::shared_test(), &env.git, &v, STAMP).unwrap();
        drop(armed);
        assert_eq!(read(&v, "Note.md"), "one\ntwo, resolved by hand\n", "plain {plain}");
        assert_eq!(shelved_texts(&saved.shelved), vec![MARKED.to_string()]);

        let env = Env::new(&format!("marker-gone-{plain}"));
        let v = marked(&env, "v");
        // the break: in `restore_marked` make the `NotFound` arm write the file (`create_new`): the deleted note is back
        let armed = their_moments(&v.join("Note.md"), &[None], plain, 1);
        let saved = restore_marker_files(crate::git::TreeGuard::shared_test(), &env.git, &v, STAMP).unwrap();
        drop(armed);
        assert!(!v.join("Note.md").exists(), "deleted meanwhile: it stays deleted, plain {plain}");
        assert_eq!(shelved_texts(&saved.shelved), vec![MARKED.to_string()]);
    }
}

// spec: SYNC-124, DATA-003
#[test]
fn sync_124_a_file_with_markers_that_is_saved_at_every_try_is_an_error_and_the_next_run_shelves_its_newest_text() {
    let env = Env::new("marker-tries");
    let v = marked(&env, "v");
    if !shale_fsio::exchange_supported(&v) {
        return;
    }
    let theirs: Vec<Theirs> = (1..=NOTE_TRIES).map(|n| saves(&marked_text(n))).collect();
    // the break: in `restore_marked` read `for _ in 0..1` instead of `for _ in 0..NOTE_TRIES` (one text only is shelved) or end the loop with `Ok(())` (no error)
    let armed = their_moments(&v.join("Note.md"), &theirs, false, 0);
    let e = restore_marker_files(crate::git::TreeGuard::shared_test(), &env.git, &v, STAMP).unwrap_err();
    drop(armed);
    assert!(e.contains("again and again"), "{e}");
    assert_eq!(read(&v, "Note.md"), marked_text(NOTE_TRIES), "the newest text is still in the file");
    // the next run, no fault: the newest text is shelved too, and the file gets the commit's text
    let saved = restore_marker_files(crate::git::TreeGuard::shared_test(), &env.git, &v, STAMP).unwrap();
    assert_eq!(read(&v, "Note.md"), "one\ntwo\n");
    assert_eq!(saved.shelved.len(), 1);
    assert_eq!(fs::read_to_string(&saved.shelved[0]).unwrap(), marked_text(NOTE_TRIES));
}
