//! What the person wrote after the answer is held from every file a block can be cut from, whatever its encoding (CHAT-577, #1457, #1483): against real `git`, local bare
//! repositories and the history of a vault.

use super::purge_blocks_tests::{red, with_blocks, NOTE, SECRET};
use super::purge_sync_tests::gc;
use crate::git::history::{self, Reason, Request};
use crate::git::purge::*;
use crate::git::tests::{write, Env};
use crate::git::TreeLock;
use crate::own::canon::value;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A block with umlauts, written again after the answer; an older draft of the deleted text had the same words.
const RETYPED: &str = "für schön, größer: RETYPED äöü";

/// The bytes of a text in Latin-1 (every character is below 256).
fn latin1(s: &str) -> Vec<u8> {
    s.chars().map(|c| u8::try_from(u32::from(c)).expect("a Latin-1 character")).collect()
}

/// The bytes of a text in UTF-16 with a byte order mark.
fn utf16(s: &str, le: bool) -> Vec<u8> {
    let mut out = if le { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for u in s.encode_utf16() {
        out.extend(if le { u.to_le_bytes() } else { u.to_be_bytes() });
    }
    out
}

/// A file of the vault in Latin-1.
fn put(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, latin1(text)).unwrap();
}

fn objects_of(env: &Env, dir: &Path) -> String {
    String::from_utf8_lossy(&env.git.run(dir, &[std::ffi::OsStr::new("cat-file"), std::ffi::OsStr::new("--batch-all-objects"), std::ffi::OsStr::new("--batch")]).unwrap().stdout).into_owned()
}

fn snap(env: &Env, repo: &history::Repo) {
    history::snapshot(repo, &env.opts("laptop"), &Request::new(Reason::Save, vec![PathBuf::from(NOTE)]), &TreeLock::default(), Duration::from_secs(5)).unwrap();
}

// spec: CHAT-577, OWN-016, DATA-026
#[test]
fn chat_577_a_latin1_block_written_again_after_the_answer_stays_in_complete_the_file_and_the_history_of_both_devices() {
    // the break: in `owned::values_in` decode with `String::from_utf8_lossy(&bytes)` instead of `vault::decode_note`: the value of the block with umlauts is not the one of the history, so it is
    // not held, goes with the older draft, and is cut from the note and the history
    let env = Env::new("held-latin1");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    put(&a, NOTE, &with_blocks(&[RETYPED]));
    env.sync(&a);
    put(&a, NOTE, &with_blocks(&[SECRET]));
    env.sync(&a);
    env.sync(&b);
    let after = with_blocks(&[RETYPED]);
    put(&a, NOTE, &after);
    env.sync(&a);
    let repo = history::locate(&env.git, &a, &env.folder("data/history-a")).unwrap();
    let reds = [Redaction { blocks: vec![value(SECRET)], ..red() }];
    let done = complete(&repo, &reds).unwrap();
    assert!(done[0].blocks.contains(&value(SECRET)), "the block of the answer goes");
    assert!(!done[0].blocks.contains(&value(RETYPED)), "the block that the note holds now is no older draft");
    let Outcome::NeedsConsent(ask) = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No).unwrap() else { panic!("asks") };
    let Outcome::Purged { pushed, .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::Given { tip: ask.tip.unwrap() }).unwrap() else { panic!("purged") };
    assert!(pushed);
    gc(&env, &remote);
    let all = objects_of(&env, &remote);
    assert!(!all.contains(SECRET), "the deleted block is gone from the server");
    assert!(all.contains("RETYPED"), "the block that was written again is still in the history");
    assert_eq!(fs::read(a.join(NOTE)).unwrap(), latin1(&after), "the note of the device of the answer is byte for byte what it was");
    // the second device takes the marker in
    env.sync(&b);
    assert_eq!(fs::read(b.join(NOTE)).unwrap(), latin1(&after), "the second device's note has the block too, in Latin-1");
    let all_b = objects_of(&env, &b);
    assert!(!all_b.contains(SECRET) && all_b.contains("RETYPED"));
}

// spec: CHAT-577, OWN-016
#[test]
fn chat_577_a_note_that_was_moved_and_an_older_copy_in_the_trash_protect_what_the_person_wrote_in_the_real_note() {
    // the break: in `owned::held_values` stop at the first note that holds the message (as the walk did), or walk the trash with the rest: of three files that hold the message at most one
    // is read, whatever order the folder lists them in, so a block of the others goes with the drafts
    const D1: &str = "kept in the moved note D1TOKEN";
    const D2: &str = "kept in a second copy D2TOKEN";
    const D3: &str = "only in the trash D3TOKEN";
    let env = Env::new("held-moved");
    let vault = env.folder("vault");
    let repo = history::locate(&env.git, &vault, &env.folder("data/history")).unwrap();
    history::ensure(&repo).unwrap();
    for v in [with_blocks(&[D1, D2, D3]), with_blocks(&[SECRET, D1, D2, D3])] {
        write(&vault, NOTE, &v);
        snap(&env, &repo);
    }
    // the person moved the note and made a copy of it; the trash has an older copy with another block
    fs::remove_file(vault.join(NOTE)).unwrap();
    write(&vault, "Moved/Dev moved.md", &with_blocks(&[D1]));
    write(&vault, "Elsewhere/Copy of Dev.md", &with_blocks(&[D2]));
    write(&vault, &format!(".trash/2026-11-20/{NOTE}"), &with_blocks(&[D3]));
    let reds = [red()];
    let done = complete(&repo, &reds).unwrap();
    let got: BTreeSet<String> = done[0].blocks.iter().cloned().collect();
    assert_eq!(got, BTreeSet::from([value(SECRET), value(D3)]), "the blocks of the notes outside the trash are held, the one that only the trash holds goes");
    let Outcome::Purged { .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No).unwrap() else { panic!("purged") };
    let all = repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"]);
    assert!(all.contains("D1TOKEN") && all.contains("D2TOKEN"), "what the person holds stays in the history");
    assert!(!all.contains("D3TOKEN") && !all.contains(SECRET), "the deleted block and the draft that nothing holds go");
    // with no note outside the trash, the trash is what the person has left
    fs::remove_file(vault.join("Moved/Dev moved.md")).unwrap();
    fs::remove_file(vault.join("Elsewhere/Copy of Dev.md")).unwrap();
    let held = crate::note_rules::held_values(&vault, Path::new(NOTE), &[], super::purge_blocks_tests::TWO).unwrap();
    assert_eq!(held, BTreeSet::from([value(D3)]));
}

// spec: CHAT-577, CHAT-571
#[test]
fn chat_577_a_utf16_note_with_the_block_id_stops_the_purge_by_name_and_one_without_it_does_not() {
    // the break: in `owned::values_in` return `Ok(false)` where `decode_note` fails, or leave out the UTF-16 forms in `vault::bytes_may_hold`: the purge then runs although a note that may hold the person's blocks was not read
    for le in [true, false] {
        let env = Env::new(&format!("held-utf16-{le}"));
        let vault = env.folder("vault");
        let repo = history::locate(&env.git, &vault, &env.folder("data/history")).unwrap();
        history::ensure(&repo).unwrap();
        write(&vault, NOTE, &with_blocks(&[SECRET]));
        snap(&env, &repo);
        let log = repo.run_for_test(&["log", "--format=%H"]);
        let wide = vault.join("Other/Wide.md");
        fs::create_dir_all(wide.parent().unwrap()).unwrap();
        fs::write(&wide, utf16(&format!("a copy\n\nhello ^{}\n", super::purge_blocks_tests::TWO), le)).unwrap();
        let err = complete(&repo, &[red()]).unwrap_err();
        assert!(err.contains("Wide.md"), "{err}");
        let err = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No).unwrap_err();
        assert!(err.contains("Wide.md"), "{err}");
        assert_eq!(repo.run_for_test(&["log", "--format=%H"]), log, "nothing was rewritten");
        assert!(repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"]).contains(SECRET));
        assert_eq!(fs::read(&wide).unwrap(), utf16(&format!("a copy\n\nhello ^{}\n", super::purge_blocks_tests::TWO), le), "the note is as it was");
        // a UTF-16 note that does not hold the id is no reason to stop
        fs::write(&wide, utf16("an unrelated note\n", le)).unwrap();
        let Outcome::Purged { .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No).unwrap() else { panic!("purged") };
        assert!(!repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"]).contains(SECRET));
    }
}

// spec: CHAT-577
#[test]
fn chat_577_a_file_may_hold_a_text_as_utf8_or_as_utf16_with_a_mark() {
    // the break: in `bytes_may_hold` test the UTF-16 forms without looking at the mark, or the wrong byte order for a mark
    let id = "m-0000000000000002";
    assert!(crate::vault::bytes_may_hold(format!("x ^{id}\n").as_bytes(), id));
    assert!(crate::vault::bytes_may_hold(&latin1(&format!("für ^{id}")), id), "a single-byte note holds the id in ASCII");
    assert!(!crate::vault::bytes_may_hold(b"nothing here", id));
    for le in [true, false] {
        assert!(crate::vault::bytes_may_hold(&utf16(&format!("x ^{id}"), le), id));
        assert!(!crate::vault::bytes_may_hold(&utf16("x ^m-0000000000000003", le), id));
    }
    // without a mark there is no UTF-16 to look for, and a mark of the other order finds nothing
    let mut unmarked = utf16(&format!("x ^{id}"), true);
    unmarked.drain(..2);
    assert!(!crate::vault::bytes_may_hold(&unmarked, id));
    let mut wrong = utf16(&format!("x ^{id}"), true);
    wrong[..2].copy_from_slice(&[0xfe, 0xff]);
    assert!(!crate::vault::bytes_may_hold(&wrong, id));
}
